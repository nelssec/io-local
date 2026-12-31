//! RNLink `0xB81D` application-layer protocol responder (`0x10` Guest Auth, `0xF3` Diagnostics, `0x09` OTA Preflight).
//!
//! Implements:
//! - **OpenRayneo Guest Registration (`Business::Control` = `0x10`)**:
//!   - `cmd 17` device info exchange (reports unbound identity matching GATT `0x0017`)
//!   - `cmd 24 -> cmd 25` SHA-256 mutual challenge/proof with the OpenRayneo guest salt
//! - **Diagnostic & Telemetry Service (`Business::Telemetry` = `0xF3`, `docs/hw/boot.md` §6)**:
//!   - `kind = 1`: BLE link statistics JSON
//!   - `kind = 3`: Boot / trial / analog status JSON
//!   - `kind = 4`: `{"from":F}` persistent RAM log chunk + metadata
//!   - `kind = 5`: Live board telemetry JSON (batteries, crown, page, IMU, display)
//!   - `kind = 6`: `{"end":1}` cleanly signals [`BleAppCommand::EndTrialAndRollback`]
//!   - `kind = 20..=23`: read-only copies of the storage chips (`io_local_storage::backup`)
//!   - `kind = 30`, `31`, `40`: once the microphone test and the link speed test. Not used
//!     again; a phone that still asks gets no answer
//!   - `kind = 32`: `{"on":0|1}` or `{}` the microphone stream: listen or stop, and how it stands
//!   - `kind = 33`: `{"boot":B,"ack":A,"seq":S,"off":O}` a piece of a block of the stream
//!   - `kind = 34`: sent unasked: `{"head":H}` there are blocks nobody has read
//!   - `kind = 35`: `{"go":1}` or `{}` the ten-second test of the bone-conduction microphone:
//!     start it, or only ask how it stands; the rows measured so far come with the answer
//!   - `kind = 36`: `{"go":1}` or `{}` the ten-second test of the bone-conduction and left
//!     microphones together, in the same way
//!   - `kind = 50`: `{"mark":N}` or `{}` the compass's set-up: a step of it, or only how it
//!     stands (`io_local_imu::mag_setup`)
//!   - `kind = 51`: `{}` or `{"keep":1}` the kept record of what the battery-powered chips hold
//!     ([`HELD_KIND`])
//!   - `kind = 52`: `{"on":0|1}` or `{}` the mark for the wearer's own voice ([`WEARER_KIND`])
//!   - `kind = 60`: `{"on":0|1}` or `{}` the microphone's sound collected in blocks
//!     ([`MIC_BLOCKS_KIND`])
//! - **OTA Read-Only Preflight (`Business::Ota` = `0x09`)**:
//!   - `kind = 1`: reports `{"OsVersion":"io-local 0.1.0"}`
//!   - `kind = 2`: reports `{"BatteryLevel":<pct>}`
//!   - `kind = 3` / `4` / `11`: safely rejects writes during Trial mode with
//!     `{"Result":false,"Reason":"trial_read_only"}`
//! - **Dashboard App Updates (`Business::AppUpdate` = `0xF2`)**:
//!   - `kind = 1`: no package store (`"runtimeSupported":false`). Kinds 2 to 4 get no answer.
//!   - `kind = 5` pushes only ready-made UTF-8 relay fields; the app performs no data lookups.

use core::fmt::Write;
use heapless::{String, Vec};
use io_local_pac::{mem, read8, read32};

use crate::radio::has_embedded_radio_blob;
use crate::rnlink::{self, Business, Frame, TlvIter};

/// OpenRayneo documented guest-mode salt for unbound RNLink registration (`0x10` cmd 24/25).
const OPENRAYNEO_GUEST_SALT: [u8; 16] = [
    0x07, 0x12, 0xC8, 0xAD, 0x27, 0x74, 0x41, 0x95, 0xDE, 0x5F, 0xA1, 0xEA, 0x6D, 0x02, 0x5F, 0xB8,
];

/// Maximum encoded bytes in a single outbound RNLink reply frame produced by [`LinkService`].
pub const MAX_LINK_REPLY_BYTES: usize = 640;

/// Maximum binary chunk size returned per `0xF3` kind=4 RAM log request.
const RAM_LOG_CHUNK_MAX: usize = 256;

/// The microphone stream: the phone says whether to listen and asks how it stands.
pub const AUDIO_CONTROL_KIND: u32 = 32;
/// The microphone stream: the phone reads a piece of a block and says which blocks it has.
pub const AUDIO_READ_KIND: u32 = 33;
/// The microphone stream: the glasses say, unasked, that there are blocks nobody has read.
pub const AUDIO_READY_KIND: u32 = 34;
// Kinds 35 and 36 were the tests of the bone-conduction microphone. They are not to be used again.
/// The compass's set-up, from Lens's Maintenance: `{"mark":N}` asks for a step of it (the
/// numbers are in `io_local_imu::mag_setup`), `{}` only asks how it stands.
pub const COMPASS_MARK_KIND: u32 = 50;
// Kind 37 was the radio's trials and the reading of its values. It is not to be used again.
/// The test of the extra memory, from Lens's Maintenance: `{"step":5..8}` begins it (the number says
/// how long the clock is off), `{"step":9}` has its pattern read back now, `{}` only asks. The answer
/// is `io_local_hal::psram_trial::Trial::answer`. Steps 1 to 4 and `{"release":1}` are retired: a
/// phone that still sends such a step is refused, and neither is to be used again.
pub const MEMORY_KIND: u32 = 38;
/// What the battery-powered chips held at a good moment (`io_local_sensors::held::Record`): `{}`
/// asks for the kept record, so that the phone has a copy too; `{"keep":1}` also has what they
/// hold now kept in its place. The answer: `io_local_sensors::held::Told::answer`,
/// `{"ok":1,"v":V,"st":S,"diff":D,"of":N,"in":C,"read":R,"asked":A}`, and the record's bytes (none if
/// there is none). V is the record's layout, S is 0 not looked at yet in this start, 1 all the same,
/// 2 D of N registers differ, 3 a new one was taken in this start, 4 it could not be read or taken;
/// C and R are chips, a bit each (1 the panels' supply, 2 the boost converter, 4 and 8 the left and
/// right battery's, 16 the PMU): where they differ, and which answered; A is 1 while a new one has been asked for. `{"ok":0,"err":"busy"}`
/// when the store cannot be read just now.
pub const HELD_KIND: u32 = 51;
/// "Mark my own voice", from Lens's Maintenance: `{"on":1}` has the bone-conduction pickup opened
/// beside the left microphone while listening (and its levels logged each second for ten minutes),
/// `{"on":0}` ends it, `{}` only asks. The glasses save it. The answer is
/// `io_local_hal::mic_wearer::answer`.
pub const WEARER_KIND: u32 = 52;
/// The trial of collecting the microphone's sound in blocks, from Lens's Maintenance: `{"on":1}`
/// has the DMA unit read the microphone in place of a timer, `{"on":0}` ends it, `{}` only asks.
/// Off at every start of the glasses. The answer is `io_local_hal::mic_blocks::answer`.
pub const MIC_BLOCKS_KIND: u32 = 60;
/// The most bytes of the stream in one answer. (Named for the microphone test's clip, which
/// was read in pieces of the same size.)
pub const MIC_CLIP_CHUNK: usize = 480;

/// Persistent `io-local-boot` record magic (`"ORGB"`, from the firmware's old name; it stays).
const IO_LOCAL_BOOT_MAGIC: u32 = 0x4F52_4742;

/// Diagnostic request kind handled on RNLink business `0xF3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagKind {
    /// `kind = 1`: BLE link metrics JSON.
    LinkReport,
    /// `kind = 3`: Boot / trial / analog status JSON.
    BootStatus,
    /// `kind = 4`: Persistent RAM log chunk starting at byte offset `from`.
    RamLog { from: u32 },
    /// `kind = 5`: Live board telemetry JSON (batteries, crown, page, IMU, display).
    LiveTelemetry,
    /// `kind = 6`: End-trial / rollback query (`{"end":...}`).
    EndTrial,
    /// `kind = 10`: Fast Rust BLE OTA begin (`{"size":N,"crc32":U,"sha256":"..."}`).
    FastOtaBegin,
    /// `kind = 11`: Fast Rust BLE OTA data chunk (`{"o":offset,"a":0|1}` + raw bytes).
    FastOtaData,
    /// `kind = 12`: Fast Rust BLE OTA verify & commit (`{"commit":1}`).
    FastOtaCommit,
}

/// High-level command emitted by the BLE RNLink service toward firmware control logic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BleAppCommand {
    /// Phone companion sent `0xF3` `kind = 6` `{"end":1}` to cleanly end the trial
    /// and roll back to the previous firmware.
    EndTrialAndRollback,
    /// Phone companion completed Fast Rust BLE OTA upload & verification (`0xF3` kind=12).
    CommitFastOta { size: u32, crc32: u32 },
}

/// High-level application event surfaced by [`crate::BtController::poll_ble_step`].
#[allow(clippy::large_enum_variant)] // `no_std` crate without `alloc`; inline fixed-capacity buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BleAppEvent {
    /// BLE link established on the given 12-bit HCI connection handle.
    Connected { handle: u16 },
    /// BLE link terminated with the given HCI disconnect reason.
    Disconnected { handle: u16, reason: u8 },
    /// Companion completed OpenRayneo guest authentication (`0x10` cmd 17 -> 24 -> 25).
    Registered { phone_id: [u8; 6] },
    /// A `0xF3` diagnostic/telemetry request was answered.
    DiagRequest(DiagKind),
    /// Companion requested an immediate, clean trial termination & rollback (`0xF3` kind=6 `{"end":1}`).
    EndTrialRequested,
    /// Companion completed Fast Rust BLE OTA transfer & RAM verification; ready to flash & reboot.
    FastOtaCommitReady { size: u32, crc32: u32 },
    /// Ready-made UTF-8 dashboard value received on APP_UPDATE kind=5. `index`, `count` and `rev`
    /// place a list row and are zero for a plain field, but for `index` where
    /// [`crate::dashboard_wire::takes_interim`] says so.
    DashboardSync {
        field: u8,
        index: u8,
        count: u8,
        rev: u8,
        value: Vec<u8, 512>,
    },
    /// The phone showed, changed or removed a notification (see [`crate::ancs`]).
    PhoneNotification(crate::ancs::PhoneAlert),
    /// Inbound RNLink message for another business channel (e.g. `0x0F`, `0x15`, `0xF0`, `0xF1`).
    AppMessage {
        business: Business,
        payload: Vec<u8, 512>,
    },
}

impl BleAppEvent {
    /// Map this event to a [`BleAppCommand`] if it represents an actionable control command.
    #[inline]
    pub const fn as_command(&self) -> Option<BleAppCommand> {
        match self {
            Self::EndTrialRequested => Some(BleAppCommand::EndTrialAndRollback),
            Self::FastOtaCommitReady { size, crc32 } => Some(BleAppCommand::CommitFastOta {
                size: *size,
                crc32: *crc32,
            }),
            _ => None,
        }
    }
}

/// Board telemetry & diagnostic data provider consumed by [`LinkService`] and
/// [`crate::BtController::poll_ble_step`].
pub trait DiagProvider {
    /// Firmware version reported in `0x09` OTA preflight `kind = 1`.
    fn os_version(&self) -> &str {
        "io-local 0.1.0"
    }

    /// Current battery percentage (`0..=100`) reported in `0x09` OTA preflight `kind = 2`.
    fn battery_level_pct(&self) -> u8 {
        100
    }

    /// Whether `0xF3` `kind = 6` `{"end":1}` should trigger [`BleAppCommand::EndTrialAndRollback`].
    fn can_end_trial(&self) -> bool {
        true
    }

    /// Write JSON boot/trial/analog status for `0xF3` `kind = 3` into `out`.
    fn write_boot_status_json(&mut self, out: &mut String<384>);

    /// Read up to `buf.len()` bytes of persistent RAM log starting at `from`.
    /// Returns `(bytes_written, more_available)`.
    fn read_ram_log_chunk(&mut self, from: u32, buf: &mut [u8]) -> (usize, bool);

    /// Write JSON live board telemetry (batteries, crown, page, IMU, display)
    /// for `0xF3` `kind = 5` into `out`.
    fn write_telemetry_json(&mut self, out: &mut String<384>);

    /// Handle `0xF3` `kind = 10` Fast Rust BLE OTA Begin (`size`, `crc32`, `sha256`).
    /// Writes reply JSON into `out`.
    fn fast_ota_begin(
        &mut self,
        _size: u32,
        _crc32: u32,
        _sha256: &[u8; 32],
        out: &mut String<160>,
    ) {
        let _ = out.push_str("{\"ok\":0,\"err\":\"unsupported\"}");
    }

    /// Handle `0xF3` `kind = 11` Fast Rust BLE OTA binary data chunk.
    /// Returns `true` if a JSON status reply was written into `out` and should be transmitted.
    fn fast_ota_data(
        &mut self,
        _offset: u32,
        _data: &[u8],
        _want_ack: bool,
        out: &mut String<128>,
    ) -> bool {
        let _ = out.push_str("{\"ok\":0,\"err\":\"unsupported\"}");
        true
    }

    /// Handle `0xF3` `kind = 12` Fast Rust BLE OTA verify & commit.
    /// Returns `Some((size, crc32))` if verified and ready to flash in ITCM + reboot.
    fn fast_ota_commit(&mut self, out: &mut String<160>) -> Option<(u32, u32)> {
        let _ = out.push_str("{\"ok\":0,\"err\":\"unsupported\"}");
        None
    }

    /// Answer a read-only storage request (`0xF3` kinds 20..=23, see `io_local_storage::backup`):
    /// the JSON part into `json`, bytes into `data`, returning how many of them. `None` when
    /// this firmware has no storage to read.
    fn store_request(
        &mut self,
        _kind: u32,
        _meta: &[u8],
        _json: &mut String<192>,
        _data: &mut [u8; io_local_storage::backup::CHUNK],
    ) -> Option<usize> {
        None
    }

    /// The microphone stream is told to listen (`Some(true)`) or stop (`Some(false)`), or only
    /// asked how it stands (`None`). The answer goes into `json`
    /// (`{"ok":1,"want":W,"cap":C,"why":"..","boot":B,"now":N,"tail":T,"head":H,"lost":L,"over":O,"codec":1,"rd":R,"enc":E}`).
    /// `false` when this firmware has no stream.
    fn audio_control(&mut self, _on: Option<bool>, _json: &mut String<192>) -> bool {
        false
    }

    /// With an audio control message, from Lens's Maintenance switches: `"slow":1` allows
    /// the processor's clock at half pace while the display is off, `"rsl":1` lets the radio's
    /// controller sleep between its events; `0` forbids. Both are off at every start of the
    /// glasses. The answer's `"pw"` says how they stand.
    fn power_switches(&mut self, _slow_clock: Option<bool>, _radio_sleep: Option<bool>) {}

    /// Also with an audio control message, the trials for folded glasses, off at every start:
    /// `"dfr":1` a deeper folded rest, and `"dsl":N` the link put away once folded for N minutes
    /// (0 off). A depth (`"dsd"`) is not read: there is only that one.
    /// The answer's `"pw"` says how they stand.
    fn folded_trials(&mut self, _deeper: Option<bool>, _deep_min: Option<u32>) {}

    /// Also with an audio control message: `"push":1` asks for blocks to be sent as they are
    /// made, as pieces on the bulk path (business 0xF4), `"push":0` to be asked for each as
    /// before; `"boot":B,"ack":A` says the phone has every block below `A` of start `B`.
    /// Called before `audio_control`, whose answer has `"push":1` while blocks are sent unasked.
    fn audio_push(&mut self, _push: Option<bool>, _boot: Option<u32>, _ack: Option<u32>) {}

    /// A read of the microphone stream: the phone has every block below `ack` of start `boot`,
    /// and wants block `seq` from byte `off`. The JSON part goes into `json`
    /// (`{"ok":1,"boot":B,"seq":S,"off":O,"size":N,"tail":T,"head":H,"cap":C}`), bytes into
    /// `data`, returning how many. `None` when this firmware has no stream.
    fn audio_read(
        &mut self,
        _boot: u32,
        _ack: u32,
        _seq: u32,
        _off: u32,
        _json: &mut String<192>,
        _data: &mut [u8; MIC_CLIP_CHUNK],
    ) -> Option<usize> {
        None
    }

    /// The compass: do what `meta` asks (the request's JSON as it came: a step of the set-up,
    /// the declination, the trim, a calibration to take up, or `{}` for only how it stands;
    /// `io_local_imu::mag_setup::Setup::link` says how each is written) and write the
    /// answer's two parts, both JSON (`io_local_imu::mag_setup::Setup::answer` says what is in
    /// them; `{"ok":0,"err":".."}` in `json` when there is no compass). `false` when this
    /// firmware has no compass at all: the phone then gets no answer, as from a firmware that
    /// has never heard of the kind.
    fn compass_mark(&mut self, _meta: &[u8], _json: &mut String<192>, _data: &mut String<400>) -> bool {
        false
    }

    /// What the battery-powered chips held at a good moment ([`HELD_KIND`]): the record into
    /// `data`, returning its length. `None` when this firmware keeps none: not answered.
    fn held(&mut self, _keep: bool, _json: &mut String<192>, _data: &mut [u8; MIC_CLIP_CHUNK]) -> Option<usize> {
        None
    }

    /// The mark for the wearer's own voice ([`WEARER_KIND`]): switched on or off, or only asked
    /// after. `false` when this firmware has none: the phone then gets no answer.
    fn wearer(&mut self, _on: Option<bool>, _json: &mut String<192>) -> bool {
        false
    }

    /// Collecting the microphone's sound in blocks ([`MIC_BLOCKS_KIND`]): switched on or off, or
    /// only asked after. `false` when this firmware has none: the phone then gets no answer.
    fn mic_blocks(&mut self, _on: Option<bool>, _json: &mut String<192>) -> bool {
        false
    }

    /// The test of the extra memory ([`MEMORY_KIND`]): what is asked for by its number, if anything.
    /// `false` when this firmware has none: the phone then gets no answer.
    fn memory(&mut self, _step: Option<u32>, _json: &mut String<192>) -> bool {
        false
    }
}

/// Ready-to-use default [`DiagProvider`] that reads persistent boot metadata directly
/// from `0x202E_0000` and RAM log bytes from `0x202E_2000`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultDiagProvider {
    pub battery_pct: u8,
    pub trial_mode: bool,
}

impl DefaultDiagProvider {
    pub const fn new(battery_pct: u8, trial_mode: bool) -> Self {
        Self {
            battery_pct,
            trial_mode,
        }
    }
}

impl DiagProvider for DefaultDiagProvider {
    fn battery_level_pct(&self) -> u8 {
        if self.battery_pct == 0 {
            100
        } else {
            self.battery_pct
        }
    }

    fn can_end_trial(&self) -> bool {
        self.trial_mode
    }

    fn write_boot_status_json(&mut self, out: &mut String<384>) {
        let magic = unsafe { read32(mem::BOOT_RECORD_ADDR) };
        if magic == IO_LOCAL_BOOT_MAGIC {
            let boot_count = unsafe { read32(mem::BOOT_RECORD_ADDR + 4) };
            let stage = unsafe { read32(mem::BOOT_RECORD_ADDR + 8) };
            let reason = unsafe { read32(mem::BOOT_RECORD_ADDR + 12) };
            let chip_id = unsafe { read32(mem::BOOT_RECORD_ADDR + 32) };
            let pmu_id = unsafe { read32(mem::BOOT_RECORD_ADDR + 36) };
            let _ = write!(
                out,
                "{{\"os\":\"{}\",\"profile\":\"{}\",\"bootCount\":{},\"stage\":{},\"reason\":{},\"chipId\":{},\"pmuId\":{},\"btBlob\":{}}}",
                self.os_version(),
                if self.trial_mode { "TRIAL" } else { "STAY" },
                boot_count,
                stage,
                reason,
                chip_id,
                pmu_id,
                if has_embedded_radio_blob() { 1 } else { 0 }
            );
        } else {
            let _ = write!(
                out,
                "{{\"os\":\"{}\",\"profile\":\"{}\",\"btBlob\":{}}}",
                self.os_version(),
                if self.trial_mode { "TRIAL" } else { "STAY" },
                if has_embedded_radio_blob() { 1 } else { 0 }
            );
        }
    }

    fn read_ram_log_chunk(&mut self, from: u32, buf: &mut [u8]) -> (usize, bool) {
        let total = mem::RAM_LOG_SIZE;
        let start = from as usize;
        if start >= total || buf.is_empty() {
            return (0, false);
        }
        // Scan up to the first NUL/0xFF or remaining RAM log window.
        let max_n = buf.len().min(total - start);
        let mut count = 0usize;
        while count < max_n {
            let b = unsafe { read8(mem::RAM_LOG_ADDR + (start + count) as u32) };
            if b == 0x00 || b == 0xFF {
                break;
            }
            buf[count] = b;
            count += 1;
        }
        let more = count == max_n && (start + count) < total;
        (count, more)
    }

    fn write_telemetry_json(&mut self, out: &mut String<384>) {
        let up_ms = io_local_hal::time::now_ms();
        let _ = write!(
            out,
            "{{\"uptimeMs\":{},\"batteryPct\":{},\"trial\":{}}}",
            up_ms,
            self.battery_level_pct(),
            if self.trial_mode { 1 } else { 0 }
        );
    }
}

/// Encoded outbound frames and event resulting from one inbound RNLink frame.
pub struct LinkOutcome {
    /// Optional `0x55AA` RNLink ACK frame bytes to transmit first.
    pub ack_len: usize,
    /// Optional `0xAA55` RNLink response frame bytes to transmit after ACK.
    pub reply_len: usize,
    /// Optional control command (`BleAppCommand::EndTrialAndRollback`).
    pub command: Option<BleAppCommand>,
    /// Optional high-level application event for firmware tasks.
    pub event: Option<BleAppEvent>,
}

/// RNLink session state machine (guest auth, sequence numbering, diagnostics & OTA preflight).
pub struct LinkService {
    identity_mac: [u8; 6],
    device_name: [u8; 24],
    device_name_len: usize,
    phone_id: Option<[u8; 6]>,
    registered: bool,
    tx_seq: u16,
    challenge_nonce: u32,
    /// Set by a request that held the processor for a few milliseconds (a storage read), so
    /// the Bluetooth task lets the others run before it takes the next one.
    breather_due: bool,
    /// What the connection runs at, and whether a long transfer wants it fast.
    pub speed: crate::link_speed::LinkSpeed,
}

impl LinkService {
    pub fn new(device_name: &str, identity_mac: [u8; 6]) -> Self {
        let mut s = Self {
            identity_mac,
            device_name: [0u8; 24],
            device_name_len: 0,
            phone_id: None,
            registered: false,
            tx_seq: 0,
            challenge_nonce: 0x524E_0001,
            breather_due: false,
            speed: crate::link_speed::LinkSpeed::new(),
        };
        s.set_device_name(device_name);
        s
    }

    pub fn set_device_name(&mut self, name: &str) {
        let bytes = name.as_bytes();
        let len = bytes.len().min(self.device_name.len());
        self.device_name[..len].copy_from_slice(&bytes[..len]);
        self.device_name_len = len;
    }

    #[inline]
    pub fn set_identity_mac(&mut self, identity_mac: [u8; 6]) {
        self.identity_mac = identity_mac;
    }

    /// Reset per-connection authentication state on disconnect.
    pub fn reset_session(&mut self) {
        self.phone_id = None;
        self.registered = false;
        self.speed.reset();
    }

    #[inline]
    pub const fn is_registered(&self) -> bool {
        self.registered
    }

    #[inline]
    pub const fn phone_id(&self) -> Option<[u8; 6]> {
        self.phone_id
    }

    /// Whether the request just answered took long enough that other tasks should run before
    /// the next one is taken. Reading it clears it.
    #[inline]
    pub fn take_breather(&mut self) -> bool {
        core::mem::take(&mut self.breather_due)
    }

    #[inline]
    pub fn next_sequence(&mut self) -> u16 {
        self.tx_seq = self.tx_seq.wrapping_add(1);
        self.tx_seq
    }

    /// Process a single decoded RNLink frame, writing any required ACK frame into
    /// `ack_out` (>= 16 B) and any reply frame into `reply_out` (`MAX_LINK_REPLY_BYTES`).
    pub fn handle_frame(
        &mut self,
        frame: &Frame<'_>,
        mtu: u16,
        provider: &mut impl DiagProvider,
        ack_out: &mut [u8; 16],
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> LinkOutcome {
        if frame.is_ack {
            return LinkOutcome {
                ack_len: 0,
                reply_len: 0,
                command: None,
                event: None,
            };
        }

        let ack_len = if frame.ack_required() {
            rnlink::encode_ack_frame(frame.sequence, frame.business, ack_out).unwrap_or(0)
        } else {
            0
        };

        let (reply_len, command, event) = match frame.business {
            Business::Control => {
                let (rlen, ev) = self.handle_control(frame.payload, provider, reply_out);
                (rlen, None, ev)
            }
            Business::Telemetry => self.handle_telemetry(frame.payload, mtu, provider, reply_out),
            Business::Ota => {
                let (rlen, ev) = self.handle_ota(frame.payload, provider, reply_out);
                (rlen, None, ev)
            }
            Business::AppUpdate => {
                let (rlen, ev) = self.handle_app_update(frame.payload, reply_out);
                (rlen, None, ev)
            }
            other => (0, None, Some(make_app_message(other, frame.payload))),
        };

        LinkOutcome {
            ack_len,
            reply_len,
            command,
            event,
        }
    }

    fn handle_control(
        &mut self,
        payload: &[u8],
        provider: &impl DiagProvider,
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> (usize, Option<BleAppEvent>) {
        for item in TlvIter::new(payload) {
            let Ok((cmd, body)) = item else {
                break;
            };
            match cmd {
                // Command 17: Phone <-> Glasses device info exchange (OpenRayneo guest mode)
                17 => {
                    for sub in TlvIter::new(body) {
                        if let Ok((17, val)) = sub
                            && val.len() == 6
                        {
                            let mut pid = [0u8; 6];
                            pid.copy_from_slice(val);
                            self.phone_id = Some(pid);
                        }
                    }
                    let reply_len = self.encode_cmd17_reply(provider, reply_out);
                    return (reply_len, None);
                }
                // Command 24 -> Command 25: Mutual SHA-256 guest challenge/response
                24 => {
                    let mut client_challenge: Option<&[u8]> = None;
                    let mut client_proof: Option<&[u8]> = None;
                    for (tag, val) in TlvIter::new(body).flatten() {
                        match tag {
                            16 => client_challenge = Some(val),
                            17 => client_proof = Some(val),
                            _ => {}
                        }
                    }

                    let (Some(phone_id), Some(chal), Some(proof)) =
                        (self.phone_id, client_challenge, client_proof)
                    else {
                        return (0, None);
                    };
                    if chal.len() != 4 || proof.len() != 32 {
                        return (0, None);
                    }

                    let expected = compute_guest_proof(chal, &phone_id, &self.identity_mac);
                    if !ct_eq_32(&expected, proof) {
                        return (0, None);
                    }

                    self.registered = true;
                    let peer_chal = self.next_challenge();
                    let peer_proof = compute_guest_proof(&peer_chal, &phone_id, &self.identity_mac);
                    let reply_len = self.encode_cmd25_reply(&peer_chal, &peer_proof, reply_out);
                    return (reply_len, Some(BleAppEvent::Registered { phone_id }));
                }
                _ => {}
            }
        }
        (0, None)
    }

    fn encode_cmd17_reply(
        &mut self,
        provider: &impl DiagProvider,
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> usize {
        let mut inner = [0u8; 160];
        let mut pos = 0usize;

        // Tag 16: protocol version 1
        if let Ok(n) = rnlink::encode_tlv(16, &[0x01], &mut inner[pos..]) {
            pos += n;
        }
        // Tag 17: 6-byte device identity MAC (must match GATT Pairing Info `0x0017` bytes 0..6)
        if let Ok(n) = rnlink::encode_tlv(17, &self.identity_mac, &mut inner[pos..]) {
            pos += n;
        }
        // Tag 18: device name
        if let Ok(n) = rnlink::encode_tlv(
            18,
            &self.device_name[..self.device_name_len],
            &mut inner[pos..],
        ) {
            pos += n;
        }
        // Tag 19: unbound guest-capable state (omitting tags 25 & 26 confirms guest mode)
        if let Ok(n) = rnlink::encode_tlv(19, &[0x01], &mut inner[pos..]) {
            pos += n;
        }
        // Tag 20: firmware version
        if let Ok(n) = rnlink::encode_tlv(20, provider.os_version().as_bytes(), &mut inner[pos..]) {
            pos += n;
        }
        // Tag 22: model name
        if let Ok(n) = rnlink::encode_tlv(22, b"io-local", &mut inner[pos..]) {
            pos += n;
        }

        let mut outer = [0u8; 176];
        let Ok(outer_len) = rnlink::encode_tlv(17, &inner[..pos], &mut outer) else {
            return 0;
        };
        let seq = self.next_sequence();
        rnlink::encode_data_frame(
            seq,
            Business::Control,
            false,
            &outer[..outer_len],
            reply_out,
        )
        .unwrap_or(0)
    }

    fn encode_cmd25_reply(
        &mut self,
        peer_challenge: &[u8; 4],
        peer_proof: &[u8; 32],
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> usize {
        let mut inner = [0u8; 64];
        let mut pos = 0usize;
        if let Ok(n) = rnlink::encode_tlv(16, peer_challenge, &mut inner[pos..]) {
            pos += n;
        }
        if let Ok(n) = rnlink::encode_tlv(17, peer_proof, &mut inner[pos..]) {
            pos += n;
        }
        let mut outer = [0u8; 80];
        let Ok(outer_len) = rnlink::encode_tlv(25, &inner[..pos], &mut outer) else {
            return 0;
        };
        let seq = self.next_sequence();
        rnlink::encode_data_frame(
            seq,
            Business::Control,
            false,
            &outer[..outer_len],
            reply_out,
        )
        .unwrap_or(0)
    }

    fn handle_telemetry(
        &mut self,
        payload: &[u8],
        mtu: u16,
        provider: &mut impl DiagProvider,
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> (usize, Option<BleAppCommand>, Option<BleAppEvent>) {
        let Ok(env) = rnlink::decode_envelope(payload) else {
            return (
                0,
                None,
                Some(make_app_message(Business::Telemetry, payload)),
            );
        };

        match env.kind {
            1 => {
                let mut json = String::<320>::new();
                let _ = write!(
                    json,
                    "{{\"registered\":{},\"txSeq\":{},\"btBlob\":{},\"bwin\":{}",
                    if self.registered { 1 } else { 0 },
                    self.tx_seq,
                    if has_embedded_radio_blob() { 1 } else { 0 },
                    crate::link_speed::STORAGE_WINDOW
                );
                // The link's facts, the MTU first among them.
                self.speed.facts_mut().mtu = mtu;
                self.speed.facts().write_members(&mut json);
                let _ = json.push('}');
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    1,
                    json.as_bytes(),
                    &[],
                    reply_out,
                );
                (
                    len,
                    None,
                    Some(BleAppEvent::DiagRequest(DiagKind::LinkReport)),
                )
            }
            3 => {
                let mut json = String::<384>::new();
                provider.write_boot_status_json(&mut json);
                if json.is_empty() {
                    let _ = json.push_str("{}");
                }
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    3,
                    json.as_bytes(),
                    &[],
                    reply_out,
                );
                (
                    len,
                    None,
                    Some(BleAppEvent::DiagRequest(DiagKind::BootStatus)),
                )
            }
            4 => {
                let from = extract_json_u32(env.meta_json, "from").unwrap_or(0);
                let mut chunk = [0u8; RAM_LOG_CHUNK_MAX];
                let (size, more) = provider.read_ram_log_chunk(from, &mut chunk);
                let mut meta = String::<96>::new();
                let _ = write!(
                    meta,
                    "{{\"from\":{},\"size\":{},\"more\":{}}}",
                    from,
                    size,
                    if more { 1 } else { 0 }
                );
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    4,
                    meta.as_bytes(),
                    &chunk[..size],
                    reply_out,
                );
                (
                    len,
                    None,
                    Some(BleAppEvent::DiagRequest(DiagKind::RamLog { from })),
                )
            }
            5 => {
                let mut json = String::<384>::new();
                provider.write_telemetry_json(&mut json);
                if json.is_empty() {
                    let _ = json.push_str("{}");
                }
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    5,
                    json.as_bytes(),
                    &[],
                    reply_out,
                );
                (
                    len,
                    None,
                    Some(BleAppEvent::DiagRequest(DiagKind::LiveTelemetry)),
                )
            }
            6 => {
                let want_end = extract_json_u32(env.meta_json, "end").unwrap_or(0) == 1;
                if want_end && provider.can_end_trial() {
                    let len = self.encode_envelope_reply(
                        Business::Telemetry,
                        6,
                        b"{\"end\":1}",
                        &[],
                        reply_out,
                    );
                    (
                        len,
                        Some(BleAppCommand::EndTrialAndRollback),
                        Some(BleAppEvent::EndTrialRequested),
                    )
                } else {
                    let len = self.encode_envelope_reply(
                        Business::Telemetry,
                        6,
                        b"{\"end\":0}",
                        &[],
                        reply_out,
                    );
                    (
                        len,
                        None,
                        Some(BleAppEvent::DiagRequest(DiagKind::EndTrial)),
                    )
                }
            }
            10 => {
                let mut json = String::<160>::new();
                match (
                    extract_json_u32(env.meta_json, "size"),
                    extract_json_u32(env.meta_json, "crc32"),
                    extract_json_hex32(env.meta_json, "sha256"),
                ) {
                    (Some(size), Some(crc32), Some(sha256)) => {
                        provider.fast_ota_begin(size, crc32, &sha256, &mut json);
                    }
                    _ => {
                        let _ = json.push_str("{\"ok\":0,\"err\":\"bad_params\"}");
                    }
                }
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    10,
                    json.as_bytes(),
                    &[],
                    reply_out,
                );
                (
                    len,
                    None,
                    Some(BleAppEvent::DiagRequest(DiagKind::FastOtaBegin)),
                )
            }
            11 => {
                let offset = extract_json_u32(env.meta_json, "o").unwrap_or(u32::MAX);
                let want_ack = extract_json_u32(env.meta_json, "a").unwrap_or(0) != 0;
                let mut json = String::<128>::new();
                let should_reply = provider.fast_ota_data(offset, env.binary, want_ack, &mut json);
                self.speed.busy();
                let len = if should_reply {
                    self.encode_envelope_reply(
                        Business::Telemetry,
                        11,
                        json.as_bytes(),
                        &[],
                        reply_out,
                    )
                } else {
                    0
                };
                // Suppress per-chunk DiagRequest event churn to keep BLE transfer pipeline at max speed.
                (len, None, None)
            }
            12 => {
                let mut json = String::<160>::new();
                let want_commit = extract_json_u32(env.meta_json, "commit").unwrap_or(0) == 1;
                let ready = if want_commit {
                    provider.fast_ota_commit(&mut json)
                } else {
                    let _ = json.push_str("{\"ok\":0,\"err\":\"missing_commit\"}");
                    None
                };
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    12,
                    json.as_bytes(),
                    &[],
                    reply_out,
                );
                if let Some((size, crc32)) = ready {
                    (
                        len,
                        Some(BleAppCommand::CommitFastOta { size, crc32 }),
                        Some(BleAppEvent::FastOtaCommitReady { size, crc32 }),
                    )
                } else {
                    (
                        len,
                        None,
                        Some(BleAppEvent::DiagRequest(DiagKind::FastOtaCommit)),
                    )
                }
            }
            AUDIO_CONTROL_KIND => {
                let on = extract_json_u32(env.meta_json, "on").map(|on| on != 0);
                let mut json = String::<192>::new();
                // `"codec"` and `"kbps"`, which an older Lens sends, are read past: the sound
                // is always ADPCM.
                provider.power_switches(
                    extract_json_u32(env.meta_json, "slow").map(|on| on != 0),
                    extract_json_u32(env.meta_json, "rsl").map(|on| on != 0),
                );
                provider.folded_trials(
                    extract_json_u32(env.meta_json, "dfr").map(|on| on != 0),
                    extract_json_u32(env.meta_json, "dsl"),
                );
                provider.audio_push(
                    extract_json_u32(env.meta_json, "push").map(|push| push != 0),
                    extract_json_u32(env.meta_json, "boot"),
                    extract_json_u32(env.meta_json, "ack"),
                );
                if !provider.audio_control(on, &mut json) {
                    json.clear();
                    let _ = json.push_str("{\"ok\":0,\"err\":\"unsupported\"}");
                }
                let len = self.encode_envelope_reply(Business::Telemetry, env.kind, json.as_bytes(), &[], reply_out);
                (len, None, None)
            }
            AUDIO_READ_KIND => {
                let field = |name: &str| extract_json_u32(env.meta_json, name).unwrap_or(0);
                let mut json = String::<192>::new();
                let mut data = [0u8; MIC_CLIP_CHUNK];
                let size = match provider.audio_read(field("boot"), field("ack"), field("seq"), field("off"), &mut json, &mut data) {
                    Some(size) => size.min(data.len()),
                    None => {
                        json.clear();
                        let _ = json.push_str("{\"ok\":0,\"err\":\"unsupported\"}");
                        0
                    }
                };
                let len =
                    self.encode_envelope_reply(Business::Telemetry, env.kind, json.as_bytes(), &data[..size], reply_out);
                // The stream is made of these: none is logged or passed on.
                (len, None, None)
            }
            HELD_KIND => {
                let mut json = String::<192>::new();
                let mut data = [0u8; MIC_CLIP_CHUNK];
                let answered = provider.held(extract_json_u32(env.meta_json, "keep") == Some(1), &mut json, &mut data);
                match answered {
                    Some(size) => {
                        let size = size.min(data.len());
                        let len =
                            self.encode_envelope_reply(Business::Telemetry, env.kind, json.as_bytes(), &data[..size], reply_out);
                        (len, None, None)
                    }
                    // No such record here: not answered, like any kind this firmware does not know.
                    None => (0, None, Some(make_app_message(Business::Telemetry, payload))),
                }
            }
            MEMORY_KIND => {
                let mut json = String::<192>::new();
                if provider.memory(extract_json_u32(env.meta_json, "step"), &mut json) {
                    let len = self.encode_envelope_reply(Business::Telemetry, env.kind, json.as_bytes(), &[], reply_out);
                    (len, None, None)
                } else {
                    (0, None, Some(make_app_message(Business::Telemetry, payload)))
                }
            }
            WEARER_KIND | MIC_BLOCKS_KIND => {
                let on = match extract_json_u32(env.meta_json, "on") {
                    Some(0) => Some(false),
                    Some(1) => Some(true),
                    _ => None,
                };
                let mut json = String::<192>::new();
                let answered =
                    if env.kind == WEARER_KIND { provider.wearer(on, &mut json) } else { provider.mic_blocks(on, &mut json) };
                if answered {
                    let len = self.encode_envelope_reply(Business::Telemetry, env.kind, json.as_bytes(), &[], reply_out);
                    (len, None, None)
                } else {
                    (0, None, Some(make_app_message(Business::Telemetry, payload)))
                }
            }
            COMPASS_MARK_KIND => {
                let mut json = String::<192>::new();
                let mut data = String::<400>::new();
                if provider.compass_mark(env.meta_json, &mut json, &mut data) {
                    let len =
                        self.encode_envelope_reply(Business::Telemetry, env.kind, json.as_bytes(), data.as_bytes(), reply_out);
                    (len, None, None)
                } else {
                    // No such set-up here: not answered, like any kind this firmware does not know.
                    (0, None, Some(make_app_message(Business::Telemetry, payload)))
                }
            }
            io_local_storage::backup::KIND_REPORT..=io_local_storage::backup::KIND_STORE_LAST => {
                let mut json = String::<192>::new();
                let mut data = [0u8; io_local_storage::backup::CHUNK];
                let size = match provider.store_request(env.kind, env.meta_json, &mut json, &mut data) {
                    Some(size) => size.min(data.len()),
                    None => {
                        json.clear();
                        let _ = json.push_str("{\"ok\":0,\"err\":\"unsupported\"}");
                        0
                    }
                };
                self.breather_due = true;
                self.speed.busy();
                let len = self.encode_envelope_reply(
                    Business::Telemetry,
                    env.kind,
                    json.as_bytes(),
                    &data[..size],
                    reply_out,
                );
                // Thousands of these make up one copy: none is logged or passed on.
                (len, None, None)
            }
            _ => (
                0,
                None,
                Some(make_app_message(Business::Telemetry, payload)),
            ),
        }
    }

    fn handle_app_update(
        &mut self,
        payload: &[u8],
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> (usize, Option<BleAppEvent>) {
        let Ok(env) = rnlink::decode_envelope(payload) else {
            return (0, None);
        };
        const PACKAGE: &str = "com.nelssec.rayneo_dashboard";
        let mut json = String::<256>::new();
        match env.kind {
            // Kinds 1 to 4 put a dashboard package into the flash. The glasses keep none, and say so
            // when asked (the relay asks before anything else); 2 to 4 get no answer.
            1 => {
                let _ = write!(json, "{{\"package\":\"{}\",\"protocolVersion\":1,\"runtimeSupported\":false}}", PACKAGE);
                (self.encode_envelope_reply(Business::AppUpdate, 1, json.as_bytes(), &[], reply_out), None)
            }
            5 => {
                let field = extract_json_string(env.meta_json, "field")
                    .and_then(crate::dashboard_wire::field_id);
                // A list row says where it goes; a row without that is refused, not guessed.
                let small = |key| match extract_json_u32(env.meta_json, key) {
                    Some(value) if value <= 255 => Some(value as u8),
                    _ => None,
                };
                let place = match field {
                    Some(field) if crate::dashboard_wire::is_indexed(field) => {
                        match (small("index"), small("count"), small("rev")) {
                            (Some(index), Some(count), Some(rev)) => Some((index, count, rev)),
                            _ => None,
                        }
                    }
                    Some(field) if crate::dashboard_wire::takes_interim(field) => Some((small("interim").unwrap_or(0), 0, 0)),
                    Some(_) => Some((0, 0, 0)),
                    None => None,
                };
                let event = match (field, place) {
                    (Some(field), Some((index, count, rev))) if env.binary.len() <= 384 => {
                        Vec::from_slice(env.binary)
                            .ok()
                            .map(|value| BleAppEvent::DashboardSync {
                                field,
                                index,
                                count,
                                rev,
                                value,
                            })
                    }
                    _ => None,
                };
                let accepted = event.is_some();
                let _ = write!(
                    json,
                    "{{\"result\":{},\"package\":\"{}\"",
                    accepted, PACKAGE
                );
                if !accepted {
                    let _ = json.push_str(",\"error\":\"app_sync_rejected\"");
                }
                let _ = json.push_str("}");
                let len = self.encode_envelope_reply(
                    Business::AppUpdate,
                    env.kind,
                    json.as_bytes(),
                    &[],
                    reply_out,
                );
                (len, event)
            }
            _ => (0, None),
        }
    }

    fn handle_ota(
        &mut self,
        payload: &[u8],
        provider: &impl DiagProvider,
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> (usize, Option<BleAppEvent>) {
        let Ok(env) = rnlink::decode_envelope(payload) else {
            return (0, Some(make_app_message(Business::Ota, payload)));
        };

        match env.kind {
            // Version query -> {"OsVersion":"io-local 0.1.0"}
            1 => {
                let mut json = String::<96>::new();
                let _ = write!(json, "{{\"OsVersion\":\"{}\"}}", provider.os_version());
                let len =
                    self.encode_envelope_reply(Business::Ota, 1, json.as_bytes(), &[], reply_out);
                (len, None)
            }
            // Battery preflight -> {"BatteryLevel":<pct>}
            2 => {
                let mut json = String::<64>::new();
                let _ = write!(
                    json,
                    "{{\"BatteryLevel\":{}}}",
                    provider.battery_level_pct()
                );
                let len =
                    self.encode_envelope_reply(Business::Ota, 2, json.as_bytes(), &[], reply_out);
                (len, None)
            }
            // Storage / mode / idle checks -> safely refuse writes during Trial mode
            3 | 4 | 11 => {
                let len = self.encode_envelope_reply(
                    Business::Ota,
                    env.kind,
                    b"{\"Result\":false,\"Reason\":\"trial_read_only\"}",
                    &[],
                    reply_out,
                );
                (len, None)
            }
            _ => (0, Some(make_app_message(Business::Ota, payload))),
        }
    }

    fn encode_envelope_reply(
        &mut self,
        business: Business,
        kind: u32,
        meta_json: &[u8],
        binary: &[u8],
        reply_out: &mut [u8; MAX_LINK_REPLY_BYTES],
    ) -> usize {
        let mut env_buf = [0u8; MAX_LINK_REPLY_BYTES - rnlink::FRAME_OVERHEAD];
        let Ok(env_len) = rnlink::encode_envelope(kind, meta_json, binary, &mut env_buf) else {
            return 0;
        };
        let seq = self.next_sequence();
        rnlink::encode_data_frame(seq, business, false, &env_buf[..env_len], reply_out).unwrap_or(0)
    }

    fn next_challenge(&mut self) -> [u8; 4] {
        self.challenge_nonce = self.challenge_nonce.wrapping_add(0x9E37_79B9);
        #[cfg(target_arch = "arm")]
        let ticks = io_local_hal::time::read_fast_ticks_6mhz();
        // Host builds (tests, rnlink_stdio) have no hardware timer to read.
        #[cfg(not(target_arch = "arm"))]
        let ticks = 0u64;
        let mixed = (ticks as u32) ^ ((ticks >> 32) as u32).rotate_left(13) ^ self.challenge_nonce;
        mixed.to_be_bytes()
    }
}

fn make_app_message(business: Business, payload: &[u8]) -> BleAppEvent {
    let mut vec = Vec::<u8, 512>::new();
    let copy_len = payload.len().min(vec.capacity());
    let _ = vec.extend_from_slice(&payload[..copy_len]);
    BleAppEvent::AppMessage {
        business,
        payload: vec,
    }
}

/// Compute `SHA-256(challenge || phone_id || identity_mac || OPENRAYNEO_GUEST_SALT)`.
fn compute_guest_proof(challenge: &[u8], phone_id: &[u8; 6], identity_mac: &[u8; 6]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(challenge);
    hasher.update(phone_id);
    hasher.update(identity_mac);
    hasher.update(&OPENRAYNEO_GUEST_SALT);
    hasher.finalize()
}

/// Constant-time 32-byte digest comparison.
#[inline]
fn ct_eq_32(expected: &[u8; 32], actual: &[u8]) -> bool {
    if actual.len() != 32 {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= expected[i] ^ actual[i];
    }
    diff == 0
}

/// Extract a simple JSON string field (package IDs and semantic versions need no escapes).
pub fn extract_json_string<'a>(json: &'a [u8], key: &str) -> Option<&'a str> {
    let key_bytes = key.as_bytes();
    let mut i = 0usize;
    while i + key_bytes.len() + 2 <= json.len() {
        if json[i] == b'"'
            && &json[i + 1..i + 1 + key_bytes.len()] == key_bytes
            && json[i + 1 + key_bytes.len()] == b'"'
        {
            let mut j = i + 2 + key_bytes.len();
            while j < json.len() && json[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < json.len() && json[j] == b':' {
                j += 1;
                while j < json.len() && json[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < json.len() && json[j] == b'"' {
                    let start = j + 1;
                    let mut end = start;
                    while end < json.len() && json[end] != b'"' {
                        if json[end] == b'\\' {
                            return None;
                        }
                        end += 1;
                    }
                    if end < json.len() {
                        return core::str::from_utf8(&json[start..end]).ok();
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Extract an unsigned integer field `"<key>": <digits>` from a JSON byte slice.
pub fn extract_json_u32(json: &[u8], key: &str) -> Option<u32> {
    let key_bytes = key.as_bytes();
    if key_bytes.is_empty() || json.len() < key_bytes.len() + 3 {
        return None;
    }

    let mut i = 0usize;
    while i + key_bytes.len() + 2 <= json.len() {
        if json[i] == b'"'
            && &json[i + 1..i + 1 + key_bytes.len()] == key_bytes
            && json[i + 1 + key_bytes.len()] == b'"'
        {
            let mut j = i + 2 + key_bytes.len();
            while j < json.len() && json[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < json.len() && json[j] == b':' {
                j += 1;
                while j < json.len() && json[j].is_ascii_whitespace() {
                    j += 1;
                }
                let start = j;
                let mut val = 0u32;
                while j < json.len() && json[j].is_ascii_digit() {
                    let digit = (json[j] - b'0') as u32;
                    val = val.checked_mul(10)?.checked_add(digit)?;
                    j += 1;
                }
                if j > start {
                    return Some(val);
                }
            }
        }
        i += 1;
    }
    None
}

/// Extract a 64-character hexadecimal string field `"<key>": "<64 hex chars>"` as `[u8; 32]`.
pub fn extract_json_hex32(json: &[u8], key: &str) -> Option<[u8; 32]> {
    let key_bytes = key.as_bytes();
    if key_bytes.is_empty() || json.len() < key_bytes.len() + 68 {
        return None;
    }
    let mut i = 0usize;
    while i + key_bytes.len() + 2 <= json.len() {
        if json[i] == b'"'
            && &json[i + 1..i + 1 + key_bytes.len()] == key_bytes
            && json[i + 1 + key_bytes.len()] == b'"'
        {
            let mut j = i + 2 + key_bytes.len();
            while j < json.len() && json[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < json.len() && json[j] == b':' {
                j += 1;
                while j < json.len() && json[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j + 66 <= json.len() && json[j] == b'"' && json[j + 65] == b'"' {
                    let hex = &json[j + 1..j + 65];
                    let mut out = [0u8; 32];
                    for (idx, dst) in out.iter_mut().enumerate() {
                        let hi = hex_nibble(hex[idx * 2])?;
                        let lo = hex_nibble(hex[idx * 2 + 1])?;
                        *dst = (hi << 4) | lo;
                    }
                    return Some(out);
                }
            }
        }
        i += 1;
    }
    None
}

#[inline]
const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ============================================================================
// Pure `no_std` FIPS 180-4 SHA-256
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming `no_std` FIPS 180-4 SHA-256 hasher.
pub struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    block_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    pub const fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0u8; 64],
            block_len: 0,
            total_bytes: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.block_len > 0 {
            let take = (64 - self.block_len).min(data.len());
            self.block[self.block_len..self.block_len + take].copy_from_slice(&data[..take]);
            self.block_len += take;
            data = &data[take..];
            if self.block_len == 64 {
                let blk = self.block;
                compress(&mut self.state, &blk);
                self.block_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut blk = [0u8; 64];
            blk.copy_from_slice(&data[..64]);
            compress(&mut self.state, &blk);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.block[..data.len()].copy_from_slice(data);
            self.block_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let total_bits = self.total_bytes.wrapping_mul(8);
        self.block[self.block_len] = 0x80;
        self.block_len += 1;

        if self.block_len > 56 {
            self.block[self.block_len..64].fill(0);
            let blk = self.block;
            compress(&mut self.state, &blk);
            self.block_len = 0;
        }
        self.block[self.block_len..56].fill(0);
        self.block[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let blk = self.block;
        compress(&mut self.state, &blk);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

/// Compute a one-shot SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;

    struct Provider;

    impl DiagProvider for Provider {
        fn write_boot_status_json(&mut self, _out: &mut String<384>) {}

        fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
            (0, false)
        }

        fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
    }

    #[test]
    fn dashboard_sync_emits_ready_made_utf8_fields() {
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut provider = Provider;
        let mut request = [0u8; 256];
        let request_len = rnlink::encode_envelope(
            5,
            b"{\"package\":\"com.nelssec.rayneo_dashboard\",\"field\":\"nextEvent\"}",
            b"Next: standup",
            &mut request,
        )
        .unwrap();
        let frame = Frame::data(8, Business::AppUpdate, false, &request[..request_len]);
        let mut ack = [0u8; 16];
        let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
        let outcome = service.handle_frame(&frame, 247, &mut provider, &mut ack, &mut reply);
        assert!(outcome.reply_len > 0);
        let Some(BleAppEvent::DashboardSync {
            field,
            index,
            count,
            rev,
            value,
        }) = outcome.event
        else {
            panic!("sync did not reach the dashboard app");
        };
        assert_eq!((field, index, count, rev), (1, 0, 0, 0));
        assert_eq!(value.as_slice(), b"Next: standup");
        let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
        let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
        assert!(
            envelope
                .meta_json
                .windows(b"\"result\":true".len())
                .any(|w| w == b"\"result\":true")
        );
    }

    fn sync(meta: &[u8], value: &[u8]) -> (Option<BleAppEvent>, bool) {
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut provider = Provider;
        let mut request = [0u8; 600];
        let request_len = rnlink::encode_envelope(5, meta, value, &mut request).unwrap();
        let frame = Frame::data(8, Business::AppUpdate, false, &request[..request_len]);
        let mut ack = [0u8; 16];
        let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
        let outcome = service.handle_frame(&frame, 247, &mut provider, &mut ack, &mut reply);
        let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
        let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
        let accepted = envelope
            .meta_json
            .windows(b"\"result\":true".len())
            .any(|w| w == b"\"result\":true");
        (outcome.event, accepted)
    }

    #[test]
    fn dashboard_list_rows_carry_their_place() {
        let (event, accepted) = sync(
            br#"{"field":"todo","index":2,"count":5,"rev":41}"#,
            b"Send the deck\x1fTue 3:00 PM",
        );
        assert!(accepted);
        assert_eq!(
            event,
            Some(BleAppEvent::DashboardSync {
                field: crate::dashboard_wire::FIELD_TODO,
                index: 2,
                count: 5,
                rev: 41,
                value: Vec::from_slice(b"Send the deck\x1fTue 3:00 PM").unwrap(),
            })
        );
    }

    #[test]
    fn a_translation_says_how_far_along_it_is_and_no_other_field_does() {
        let along = |meta: &[u8]| match sync(meta, b"Wo ist") {
            (Some(BleAppEvent::DashboardSync { index, count: 0, rev: 0, .. }), true) => index,
            other => panic!("{other:?}"),
        };
        assert_eq!(along(br#"{"field":"heard","interim":1}"#), 1);
        assert_eq!(along(br#"{"field":"heard","interim":2}"#), 2);
        assert_eq!(along(br#"{"field":"translation","interim":1}"#), 1);
        // An older Lens says nothing of it, and nonsense is taken for nothing.
        assert_eq!(along(br#"{"field":"heard"}"#), 0);
        assert_eq!(along(br#"{"field":"heard","interim":300}"#), 0);
        assert_eq!(along(br#"{"field":"status","interim":1}"#), 0);
    }

    #[test]
    fn dashboard_rows_without_a_place_and_unknown_or_oversized_values_are_refused() {
        for (meta, value) in [
            (&br#"{"field":"todo"}"#[..], &b"x"[..]),
            (br#"{"field":"todo","index":2,"count":5}"#, b"x"),
            (br#"{"field":"agent","index":300,"count":5,"rev":1}"#, b"x"),
            (br#"{"field":"somethingElse"}"#, b"x"),
            (br#"{"field":"status"}"#, &[b'a'; 385]),
        ] {
            let (event, accepted) = sync(meta, value);
            assert!(event.is_none() && !accepted, "{:?}", core::str::from_utf8(meta));
        }
    }

    /// A provider with storage: every answer is as long as an answer can be.
    struct StoreProvider;

    impl DiagProvider for StoreProvider {
        fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
        fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
            (0, false)
        }
        fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
        fn store_request(
            &mut self,
            kind: u32,
            meta: &[u8],
            json: &mut String<192>,
            data: &mut [u8; io_local_storage::backup::CHUNK],
        ) -> Option<usize> {
            assert_eq!(meta, b"{\"d\":1,\"p\":65535,\"q\":3}");
            let _ = write!(json, "{{\"ok\":1,\"d\":1,\"p\":65535,\"q\":3,\"n\":544,\"c\":4294967295,\"s\":255,\"kind\":{}}}", kind);
            for (at, byte) in data.iter_mut().enumerate() {
                *byte = at as u8;
            }
            Some(data.len())
        }
    }

    /// A provider with a microphone stream.
    struct StreamProvider;
    /// What the last audio control message said of the battery trials (see `power_switches`).
    static SWITCHES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    /// What the last audio control message said of the folded trials (see `folded_trials`).
    static FOLDED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

    impl DiagProvider for StreamProvider {
        fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
        fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
            (0, false)
        }
        fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
        fn audio_control(&mut self, on: Option<bool>, json: &mut String<192>) -> bool {
            let _ = write!(json, "{{\"ok\":1,\"on\":{}}}", on.map_or(2, |on| on as u8));
            true
        }
        fn power_switches(&mut self, slow_clock: Option<bool>, radio_sleep: Option<bool>) {
            // Called (0x100); the slower clock named (2) and on (1); radio sleep named (8) and on (4).
            let said = |named: Option<bool>| named.map_or(0, |on| 2 | on as u32);
            SWITCHES.store(0x100 | said(slow_clock) | said(radio_sleep) << 2, core::sync::atomic::Ordering::Relaxed);
        }
        fn folded_trials(&mut self, deeper: Option<bool>, deep_min: Option<u32>) {
            // Deeper rest named (2) and on (1); minutes + 1 in the next byte (0: not named).
            let word = deeper.map_or(0, |on| 2 | on as u32) | deep_min.map_or(0, |min| (min + 1) << 8);
            FOLDED.store(word, core::sync::atomic::Ordering::Relaxed);
        }
        fn audio_read(
            &mut self,
            boot: u32,
            ack: u32,
            seq: u32,
            off: u32,
            json: &mut String<192>,
            data: &mut [u8; MIC_CLIP_CHUNK],
        ) -> Option<usize> {
            let _ = write!(json, "{{\"ok\":1,\"asked\":[{},{},{},{}]}}", boot, ack, seq, off);
            data[..7].fill(0xA5);
            Some(7)
        }
    }

    #[test]
    fn the_stream_is_told_and_read_in_one_frame_each_and_the_tests_that_were_removed_get_no_answer() {
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        fn meta_of<P: DiagProvider>(
            service: &mut LinkService,
            kind: u32,
            meta: &[u8],
            provider: &mut P,
        ) -> (std::string::String, usize) {
            let mut request = [0u8; 64];
            let mut ack = [0u8; 16];
            let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
            let len = rnlink::encode_envelope(kind, meta, &[], &mut request).unwrap();
            let frame = Frame::data(9, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, provider, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
            assert_eq!(envelope.kind, kind);
            (std::string::String::from_utf8(envelope.meta_json.to_vec()).unwrap(), envelope.binary.len())
        }

        // The stream: told to listen, told to stop, only asked; and a read with its four numbers.
        // The codec and rate an older Lens names are read past.
        for (meta, want) in [("{\"on\":1}", 1), ("{\"on\":0}", 0), ("{}", 2), ("{\"on\":1,\"codec\":2,\"kbps\":32}", 1)] {
            SWITCHES.store(0, core::sync::atomic::Ordering::Relaxed);
            let (meta, size) = meta_of(&mut service, AUDIO_CONTROL_KIND, meta.as_bytes(), &mut StreamProvider);
            assert_eq!((meta, size), (std::format!("{{\"ok\":1,\"on\":{want}}}"), 0));
            // A phone that says nothing of the battery trials names neither switch.
            assert_eq!(SWITCHES.load(core::sync::atomic::Ordering::Relaxed), 0x100);
        }
        // The trials: each switch is passed on as it was named, on or off.
        for (meta, want) in [("{\"slow\":1,\"rsl\":0}", 0x10B), ("{\"slow\":0}", 0x102), ("{\"rsl\":1}", 0x10C)] {
            let _ = meta_of(&mut service, AUDIO_CONTROL_KIND, meta.as_bytes(), &mut StreamProvider);
            assert_eq!(SWITCHES.load(core::sync::atomic::Ordering::Relaxed), want, "{meta}");
        }
        // The folded trials: passed on as named; a phone that says nothing names none.
        for (meta, want) in [
            ("{\"dfr\":1}", 3),
            ("{\"dfr\":0,\"dsl\":10,\"dsd\":2}", 2 | 11 << 8),
            ("{\"dsl\":0}", 1 << 8),
            ("{\"ship\":1}", 0),
            ("{\"slow\":1}", 0),
        ] {
            let _ = meta_of(&mut service, AUDIO_CONTROL_KIND, meta.as_bytes(), &mut StreamProvider);
            assert_eq!(FOLDED.load(core::sync::atomic::Ordering::Relaxed), want, "{meta}");
        }
        let (meta, size) = meta_of(
            &mut service,
            AUDIO_READ_KIND,
            b"{\"boot\":4000000000,\"ack\":5,\"seq\":6,\"off\":1920}",
            &mut StreamProvider,
        );
        assert_eq!((meta.as_str(), size), ("{\"ok\":1,\"asked\":[4000000000,5,6,1920]}", 7));
        for kind in [AUDIO_CONTROL_KIND, AUDIO_READ_KIND] {
            let (meta, size) = meta_of(&mut service, kind, b"{}", &mut Provider);
            assert_eq!((meta.as_str(), size), ("{\"ok\":0,\"err\":\"unsupported\"}", 0));
        }

        // What an older Lens may still ask: a microphone test's clip (30), a microphone test
        // (31), the link speed test (40) and its pieces. None is answered.
        let mut request = [0u8; 300];
        let mut ack = [0u8; 16];
        let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
        for (kind, meta, binary) in [
            (30u32, &b"{\"from\":0,\"clip\":0}"[..], 0usize),
            (31, b"{\"go\":1}", 0),
            (31, b"{\"go\":1,\"pair\":3}", 0),
            (40, b"{\"down\":2097152}", 0),
            (40, b"{\"up\":1}", 0),
            (40, b"{\"o\":0}", 200),
            (40, b"{\"end\":1}", 0),
        ] {
            let len = rnlink::encode_envelope(kind, meta, &[0x5A; 200][..binary], &mut request).unwrap();
            let frame = Frame::data(9, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply);
            assert_eq!(outcome.reply_len, 0, "kind {kind} was answered");
            assert!(outcome.command.is_none());
            assert!(matches!(outcome.event, Some(BleAppEvent::AppMessage { business: Business::Telemetry, .. })));
        }
    }

    #[test]
    fn a_memory_message_carries_one_number_and_is_unanswered_where_there_is_no_test() {
        struct Memory(std::vec::Vec<Option<u32>>);
        impl DiagProvider for Memory {
            fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
            fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
                (0, false)
            }
            fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
            fn memory(&mut self, step: Option<u32>, json: &mut String<192>) -> bool {
                self.0.push(step);
                let _ = json.push_str("{\"ok\":1}");
                true
            }
        }
        assert_eq!(MEMORY_KIND, 38);
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut memory = Memory(std::vec::Vec::new());
        let (mut request, mut ack, mut reply) = ([0u8; 100], [0u8; 16], [0u8; MAX_LINK_REPLY_BYTES]);
        for (meta, asked) in [
            (&b"{}"[..], None),
            (b"{\"step\":5}", Some(5)),
            (b"{\"step\":9}", Some(9)),
            // Retired: only asks how it stands.
            (b"{\"release\":1}", None),
        ] {
            let len = rnlink::encode_envelope(MEMORY_KIND, meta, &[], &mut request).unwrap();
            let frame = Frame::data(4, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut memory, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            assert_eq!(rnlink::decode_envelope(decoded.payload).unwrap().kind, MEMORY_KIND);
            assert_eq!(memory.0.last(), Some(&asked));
        }
        let len = rnlink::encode_envelope(MEMORY_KIND, b"{\"step\":5}", &[], &mut request).unwrap();
        let frame = Frame::data(6, Business::Telemetry, false, &request[..len]);
        assert_eq!(service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply).reply_len, 0);
    }

    #[test]
    fn the_mark_for_the_wearers_voice_is_switched_only_by_0_or_1_and_unanswered_where_there_is_none() {
        struct Marker(std::vec::Vec<Option<bool>>);
        impl DiagProvider for Marker {
            fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
            fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
                (0, false)
            }
            fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
            fn wearer(&mut self, on: Option<bool>, json: &mut String<192>) -> bool {
                self.0.push(on);
                let _ = json.push_str("{\"ok\":1}");
                true
            }
        }
        // Never one of the numbers that are retired.
        assert_eq!(WEARER_KIND, 52);
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut marker = Marker(std::vec::Vec::new());
        let (mut request, mut ack, mut reply) = ([0u8; 100], [0u8; 16], [0u8; MAX_LINK_REPLY_BYTES]);
        for (meta, on) in [(&b"{}"[..], None), (b"{\"on\":1}", Some(true)), (b"{\"on\":0}", Some(false)), (b"{\"on\":2}", None)] {
            let len = rnlink::encode_envelope(WEARER_KIND, meta, &[], &mut request).unwrap();
            let frame = Frame::data(4, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut marker, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            assert_eq!(rnlink::decode_envelope(decoded.payload).unwrap().kind, WEARER_KIND);
            assert_eq!(marker.0.last(), Some(&on));
        }
        let len = rnlink::encode_envelope(WEARER_KIND, b"{\"on\":1}", &[], &mut request).unwrap();
        let frame = Frame::data(6, Business::Telemetry, false, &request[..len]);
        assert_eq!(service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply).reply_len, 0);
    }

    #[test]
    fn collecting_in_blocks_is_switched_only_by_0_or_1_and_is_not_the_wearers_mark() {
        struct Blocks(std::vec::Vec<Option<bool>>);
        impl DiagProvider for Blocks {
            fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
            fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
                (0, false)
            }
            fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
            fn mic_blocks(&mut self, on: Option<bool>, json: &mut String<192>) -> bool {
                self.0.push(on);
                let _ = json.push_str("{\"ok\":1}");
                true
            }
        }
        assert_eq!(MIC_BLOCKS_KIND, 60);
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut blocks = Blocks(std::vec::Vec::new());
        let (mut request, mut ack, mut reply) = ([0u8; 100], [0u8; 16], [0u8; MAX_LINK_REPLY_BYTES]);
        for (meta, on) in [(&b"{}"[..], None), (b"{\"on\":1}", Some(true)), (b"{\"on\":0}", Some(false)), (b"{\"on\":2}", None)] {
            let len = rnlink::encode_envelope(MIC_BLOCKS_KIND, meta, &[], &mut request).unwrap();
            let frame = Frame::data(4, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut blocks, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            assert_eq!(rnlink::decode_envelope(decoded.payload).unwrap().kind, MIC_BLOCKS_KIND);
            assert_eq!(blocks.0.last(), Some(&on));
        }
        // The other switch does not reach it, and a firmware without it does not answer.
        let len = rnlink::encode_envelope(WEARER_KIND, b"{\"on\":1}", &[], &mut request).unwrap();
        let frame = Frame::data(6, Business::Telemetry, false, &request[..len]);
        assert_eq!(service.handle_frame(&frame, 247, &mut blocks, &mut ack, &mut reply).reply_len, 0);
        assert_eq!(blocks.0.len(), 4);
        let len = rnlink::encode_envelope(MIC_BLOCKS_KIND, b"{\"on\":1}", &[], &mut request).unwrap();
        let frame = Frame::data(7, Business::Telemetry, false, &request[..len]);
        assert_eq!(service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply).reply_len, 0);
    }

    #[test]
    fn the_compass_set_up_passes_the_step_on_and_is_unanswered_where_there_is_none() {
        struct Compass(std::vec::Vec<Option<u32>>);
        impl DiagProvider for Compass {
            fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
            fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
                (0, false)
            }
            fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
            fn compass_mark(&mut self, meta: &[u8], json: &mut String<192>, data: &mut String<400>) -> bool {
                let ask = extract_json_u32(meta, "mark");
                self.0.push(ask);
                let _ = write!(json, "{{\"ok\":1,\"st\":0,\"pose\":{}}}", ask.unwrap_or(0));
                let _ = data.push_str("{\"mount\":[9802,-6467,-6246]}");
                true
            }
        }
        assert_eq!(COMPASS_MARK_KIND, 50);
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut compass = Compass(std::vec::Vec::new());
        let mut request = [0u8; 100];
        let mut ack = [0u8; 16];
        let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
        for (meta, ask, answer) in [
            (&b"{\"mark\":1}"[..], Some(1), "{\"ok\":1,\"st\":0,\"pose\":1}"),
            (b"{\"mark\":8}", Some(8), "{\"ok\":1,\"st\":0,\"pose\":8}"),
            (b"{}", None, "{\"ok\":1,\"st\":0,\"pose\":0}"),
        ] {
            let len = rnlink::encode_envelope(COMPASS_MARK_KIND, meta, &[], &mut request).unwrap();
            let frame = Frame::data(4, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut compass, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
            assert_eq!(envelope.kind, COMPASS_MARK_KIND);
            assert_eq!(core::str::from_utf8(envelope.meta_json).unwrap(), answer);
            assert_eq!(envelope.binary, b"{\"mount\":[9802,-6467,-6246]}");
            assert_eq!(compass.0.last(), Some(&ask));
            assert!(outcome.command.is_none() && outcome.event.is_none());
        }
        // The longest answer there can be fits a reply: 192 and 400 bytes.
        struct Full;
        impl DiagProvider for Full {
            fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
            fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
                (0, false)
            }
            fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
            fn compass_mark(&mut self, _meta: &[u8], json: &mut String<192>, data: &mut String<400>) -> bool {
                while json.push('j').is_ok() {}
                while data.push('d').is_ok() {}
                true
            }
        }
        let len = rnlink::encode_envelope(COMPASS_MARK_KIND, b"{}", &[], &mut request).unwrap();
        let frame = Frame::data(5, Business::Telemetry, false, &request[..len]);
        let outcome = service.handle_frame(&frame, 247, &mut Full, &mut ack, &mut reply);
        let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
        let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
        assert_eq!((envelope.meta_json.len(), envelope.binary.len()), (192, 400));
        // A firmware without the set-up says nothing, so the phone's wait runs out.
        let len = rnlink::encode_envelope(COMPASS_MARK_KIND, b"{\"mark\":1}", &[], &mut request).unwrap();
        let frame = Frame::data(6, Business::Telemetry, false, &request[..len]);
        let outcome = service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply);
        assert_eq!(outcome.reply_len, 0);
    }

    #[test]
    fn the_kept_record_is_read_whole_and_a_new_one_is_taken_only_when_asked() {
        struct Keeper(std::vec::Vec<bool>);
        impl DiagProvider for Keeper {
            fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
            fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
                (0, false)
            }
            fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
            fn held(&mut self, keep: bool, json: &mut String<192>, data: &mut [u8; MIC_CLIP_CHUNK]) -> Option<usize> {
                self.0.push(keep);
                let _ = json.push_str("{\"ok\":1}");
                data[..192].fill(0xA5);
                Some(192)
            }
        }
        assert_eq!(HELD_KIND, 51);
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut keeper = Keeper(std::vec::Vec::new());
        let mut request = [0u8; 100];
        let mut ack = [0u8; 16];
        let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
        for meta in [&b"{}"[..], b"{\"keep\":0}", b"{\"keep\":1}"] {
            let len = rnlink::encode_envelope(HELD_KIND, meta, &[], &mut request).unwrap();
            let frame = Frame::data(4, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut keeper, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
            assert_eq!((envelope.kind, envelope.binary), (HELD_KIND, &[0xA5; 192][..]));
        }
        assert_eq!(keeper.0, [false, false, true]);
        // A firmware that keeps none says nothing.
        let len = rnlink::encode_envelope(HELD_KIND, b"{}", &[], &mut request).unwrap();
        let frame = Frame::data(6, Business::Telemetry, false, &request[..len]);
        assert_eq!(service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply).reply_len, 0);
    }

    #[test]
    fn the_retired_microphone_and_radio_tests_get_no_answer() {
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let (mut request, mut ack, mut reply) = ([0u8; 100], [0u8; 16], [0u8; MAX_LINK_REPLY_BYTES]);
        for kind in [35, 36, 37] {
            let len = rnlink::encode_envelope(kind, b"{\"go\":1}", &[], &mut request).unwrap();
            let frame = Frame::data(4, Business::Telemetry, false, &request[..len]);
            assert_eq!(service.handle_frame(&frame, 247, &mut StreamProvider, &mut ack, &mut reply).reply_len, 0);
        }
    }

    #[test]
    fn a_storage_read_fills_one_frame_asks_for_a_breather_and_is_refused_without_storage() {
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let mut request = [0u8; 64];
        let mut ack = [0u8; 16];
        let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
        for kind in 20..=23u32 {
            let len = rnlink::encode_envelope(kind, b"{\"d\":1,\"p\":65535,\"q\":3}", &[], &mut request).unwrap();
            let frame = Frame::data(9, Business::Telemetry, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut StoreProvider, &mut ack, &mut reply);
            assert!(outcome.event.is_none() && outcome.command.is_none());
            assert!(outcome.reply_len > 544, "the longest answer must fit one frame");
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
            assert_eq!(envelope.kind, kind);
            assert_eq!(envelope.binary.len(), 544);
            assert!(envelope.binary.iter().enumerate().all(|(at, byte)| *byte == at as u8));
            assert_eq!(extract_json_u32(envelope.meta_json, "c"), Some(u32::MAX));
            assert!(service.take_breather());
            assert!(!service.take_breather(), "asked for once");

            // Firmware with no storage says so, and still answers.
            let outcome = service.handle_frame(&frame, 247, &mut Provider, &mut ack, &mut reply);
            let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
            let envelope = rnlink::decode_envelope(decoded.payload).unwrap();
            assert_eq!(envelope.meta_json, b"{\"ok\":0,\"err\":\"unsupported\"}");
            assert!(envelope.binary.is_empty());
            let _ = service.take_breather();
        }
        // Kinds 24 to 28 (the audio store's test, status, forget, keep and read) go the same way; 29 does not.
        let len = rnlink::encode_envelope(28, b"{\"d\":1,\"p\":65535,\"q\":3}", &[], &mut request).unwrap();
        let frame = Frame::data(9, Business::Telemetry, false, &request[..len]);
        let outcome = service.handle_frame(&frame, 247, &mut StoreProvider, &mut ack, &mut reply);
        let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
        assert_eq!(rnlink::decode_envelope(decoded.payload).unwrap().kind, 28);
        let len = rnlink::encode_envelope(29, b"{}", &[], &mut request).unwrap();
        let frame = Frame::data(9, Business::Telemetry, false, &request[..len]);
        let outcome = service.handle_frame(&frame, 247, &mut StoreProvider, &mut ack, &mut reply);
        assert_eq!(outcome.reply_len, 0);
    }

    #[test]
    fn dashboard_packages_are_not_supported() {
        let mut service = LinkService::new("IoLocalTest", [1, 2, 3, 4, 5, 6]);
        let (mut request, mut ack, mut reply) = ([0u8; 256], [0u8; 16], [0u8; MAX_LINK_REPLY_BYTES]);
        for kind in 1..=4 {
            let len = rnlink::encode_envelope(kind, b"{\"package\":\"com.nelssec.rayneo_dashboard\",\"protocolVersion\":1}", &[], &mut request).unwrap();
            let frame = Frame::data(7, Business::AppUpdate, false, &request[..len]);
            let outcome = service.handle_frame(&frame, 247, &mut Provider, &mut ack, &mut reply);
            assert!(outcome.event.is_none() && outcome.command.is_none());
            if kind == 1 {
                let (decoded, _) = rnlink::decode_frame(&reply[..outcome.reply_len]).unwrap();
                let answer = rnlink::decode_envelope(decoded.payload).unwrap();
                assert_eq!(answer.meta_json, b"{\"package\":\"com.nelssec.rayneo_dashboard\",\"protocolVersion\":1,\"runtimeSupported\":false}");
            } else {
                assert_eq!(outcome.reply_len, 0);
            }
        }
    }
}
