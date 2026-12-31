//! The firmware's RNLink responder on stdin/stdout, so the relay's real transport can be tested
//! against the real firmware code without glasses.
//!
//! Runs the same pieces `io-local-firmware` wires together on the device: the 1024-byte GATT
//! frame decoder, [`LinkService`], the dashboard package store (on an in-memory NOR that only
//! clears bits, like the real part), the shell's settings handling and the dashboard feed.
//! The event dispatch below mirrors `handle_ble_app_event` and `send_ble_outbound` in
//! `io-local-firmware/src/main.rs`; that file is ARM-only and cannot be linked here.
//!
//! One command per line, hex payloads:
//! - `W <hex>`  bytes written to the RNLink write characteristic
//! - `P`        read the pairing-info characteristic
//! - `F <n>`    read dashboard text field `n`
//! - `B`        power-cycle: drop the BLE session and re-read the package store from flash
//! - `I <what>` the wearer does something: `open` (start the dashboard from the home screen),
//!   `up`, `down`, `turn` (a click down that begins a turn), `press`, `tap`, `double`, `long` (press), `shake`, `wake`, `fold`, `unfold`, or
//!   `apps` (the menu's list of hosted apps), or `prompter` (the teleprompter)
//! - `T <ms>`   let that much time pass (timers count down only by this)
//! - `A <new|changed|gone> <number> <category> <app>|<title>|<message>|<yes button>|<no button>|<second line>`
//!   a notification on the phone; replies with `A` and the banner that shows
//! - `C <0|1>`  the phone link goes down or comes up
//! - `S`        read the words on the lens: the open app and view, then top line, body, bottom line
//! - `V <name>` save a picture of the lens as `$IO_LOCAL_SIM_SHOTS/<name>.png`, if that is set
//! - `M <what>` about the mirror: `folded`, `low` (the battery), `hot`, `early` (just started) or
//!   `fine` (none of them), and always the picture the glasses show now, two pixels to a byte
//! - `O <0|1>`  the microphone's sound is made again: `1` as Opus, which glasses with an older
//!   build could be asked for; `0` as ADPCM, which is all the glasses make now
//! - `K <0|1>`  the glasses have just started, or are updating (`1`): nothing may be written to
//!   their storage, so an "I have it" from the phone is refused; `0`: it may again
//!
//! Replies: `N <hex>` per notification, `P <hex>`, `F <hex>`, `S <hex of UTF-8 lines>`, then `.`
//! when the command is done.

use std::io::{self, BufRead, Write};

use heapless::String;
use io_local_bt::link_service::MAX_LINK_REPLY_BYTES;
use io_local_bt::rnlink::{self, Business, FrameDecoder};
use io_local_bt::{BleAppEvent, DiagProvider, LinkService};
use io_local_desktop_sim::IoLocalAppSet;
use io_local_protocol::alarms::AlarmsMessage;
use io_local_protocol::system::SystemMessage;
use io_local_shell::{IoLocalShell, ShellInput, ShellOutbound};

/// Pretend storage chips for the backup requests, read from the folder named by
/// `IO_LOCAL_SIM_STORE`. `nor.parts` is a run of `[u32 offset][u32 length][bytes]`; `nand.pages`
/// a run of `[u32 page][u8 status][2176 bytes]`, where status `0xFF` makes the page unreadable.
/// All else is blank (`0xFF`), as on erased flash. Numbers are little-endian.
struct SimStore {
    nor: Vec<u8>,
    pages: std::collections::HashMap<u32, (u8, Vec<u8>)>,
    /// The area has been taken from stock: until then nothing of the wearer's is written in it.
    area: bool,
}

impl SimStore {
    fn load() -> Option<Self> {
        let folder = std::path::PathBuf::from(std::env::var_os("IO_LOCAL_SIM_STORE")?);
        let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut nor = vec![0xFFu8; io_local_bt::store_backup::NOR_BYTES as usize];
        let parts = std::fs::read(folder.join("nor.parts")).expect("IO_LOCAL_SIM_STORE/nor.parts");
        let mut at = 0;
        while at + 8 <= parts.len() {
            let (offset, len) = (word(&parts, at) as usize, word(&parts, at + 4) as usize);
            nor[offset..offset + len].copy_from_slice(&parts[at + 8..at + 8 + len]);
            at += 8 + len;
        }
        let mut pages = std::collections::HashMap::new();
        let raw = std::fs::read(folder.join("nand.pages")).expect("IO_LOCAL_SIM_STORE/nand.pages");
        const RECORD: usize = 5 + 2176;
        for record in raw.chunks_exact(RECORD) {
            pages.insert(word(record, 0), (record[4], record[5..].to_vec()));
        }
        Some(Self { nor, pages, area: false })
    }
}

impl io_local_bt::store_backup::RawStore for SimStore {
    fn nor_read(&self, offset: u32, out: &mut [u8]) -> Result<(), io_local_bt::store_backup::StorageError> {
        let start = offset as usize;
        out.copy_from_slice(self.nor.get(start..start + out.len()).ok_or(io_local_bt::store_backup::StorageError::OutOfBounds)?);
        Ok(())
    }

    fn nand_read(&self, page: u32, col: u16, out: &mut [u8]) -> Result<u8, io_local_bt::store_backup::StorageError> {
        let col = col as usize;
        match self.pages.get(&page) {
            Some((0xFF, _)) => Err(io_local_bt::store_backup::StorageError::Timeout),
            Some((status, bytes)) => {
                out.copy_from_slice(bytes.get(col..col + out.len()).ok_or(io_local_bt::store_backup::StorageError::OutOfBounds)?);
                Ok(*status)
            }
            None => {
                out.fill(0xFF);
                Ok(0)
            }
        }
    }

    fn nand_feature(&self, addr: u8) -> Result<u8, io_local_bt::store_backup::StorageError> {
        Ok(match addr {
            0xA0 => 0x38,
            0xB0 => 0x10,
            _ => 0x00,
        })
    }
}

struct Provider {
    store: Option<SimStore>,
    /// An update being received: how long it is to be, its SHA-256, and what has arrived.
    update: Option<(u32, [u8; 32], Vec<u8>)>,
    /// Once an update has been taken, the glasses call themselves this.
    version: std::string::String,
    /// The microphone stream: made the first time it is asked about.
    audio: Option<SimAudio>,
    /// The one-block storage test, once asked for.
    audio_test: Option<io_local_bt::store_backup::audio::BlockTest>,
    /// The log on the pretend chip, and the page the phone is reading.
    audio_log: Option<(io_local_bt::store_backup::audio::AudioLog, io_local_bt::store_backup::audio::PageCache)>,
    /// Nothing may be written to the storage now (`K`).
    no_writing: bool,
    /// The compass's set-up (the firmware's own), its clock in ms, and the pose the made-up
    /// wearer is holding for a mark that is being measured.
    compass: io_local_imu::mag_setup::Setup,
    compass_ms: u32,
    compass_pose: u32,
    /// How many times the lean (pose 6) has been asked for: the first time the head shakes.
    compass_lean_asked: u32,
    /// Whether the wearer will face the wrong way the next time east, and west, is asked for.
    compass_wrong: [bool; 2],
    /// The extra memory's test.
    memory: io_local_hal::psram_trial::Trial,
    /// Its pattern lies there until it is asked for; the seconds it was to lie.
    memory_lies: bool,
    memory_want_s: u32,
    /// How many times the kept record was asked after.
    held_asked: u8,
    /// "Mark my own voice" is on: the sound made from then on carries the pickup's marks.
    wearer: bool,
    mic_blocks: bool,
}

/// The start of the glasses that "recorded" what the stand-in holds from while the phone was
/// away, and what the phone's clock read when that start's clock read 0.
const SIM_STORED_BOOT: u32 = 0x0A11_D0E5;
const SIM_STORED_WALL0_S: u32 = 1_800_000_000;

/// The stand-in's microphone stream: sound that was "recorded" all at once, put through the
/// firmware's own gate, encoder and blocks, waiting in the firmware's own ring.
struct SimAudio {
    ring: io_local_hal::mic_stream::Ring,
    want: bool,
    codec: u8,
    /// The start of the glasses the blocks say they are from: another for each codec, as the
    /// sound made again is not the blocks the phone had.
    boot: u32,
    /// Whether the phone asked to be sent blocks unasked, and the sender that does it.
    push: bool,
    pusher: io_local_hal::mic_stream::Pusher,
}

/// The codec the stand-in's sound is made with: ADPCM, as on the glasses, unless the `O`
/// command makes it Opus (24 kbit/s), as an older build could.
static SIM_AUDIO_CODEC: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
const SIM_AUDIO_KBPS: u32 = 24;

const SIM_AUDIO_BOOT: u32 = 0x51A9_D1A0;
/// The glasses' clock at the first sample of the stand-in's sound.
const SIM_AUDIO_START_MS: u32 = 100_000;

/// The battery trials as the phone last set them (1 the slower clock allowed, 8 the radio may
/// sleep), and 0x80 once it has named either: only then does the status carry `"pw"`.
static SIM_POWER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

impl SimAudio {
    /// The sound is `IO_LOCAL_STANDIN_WAV` (16 kHz, one channel, 16 bits) if that is set, and
    /// otherwise a second of silence, two seconds of a 440 Hz tone and two more of silence. The
    /// tone is 1,000 high at the microphone, which the firmware's gain makes 8,000.
    /// Two seconds of silence are added after a file so that the last words come out of the gate.
    /// With `wearer` the pickup heard the wearer in the tone's first second only.
    fn new(wearer: bool) -> Self {
        let mut pcm: Vec<i16> = match std::env::var("IO_LOCAL_STANDIN_WAV") {
            Ok(path) => {
                let bytes = std::fs::read(&path).expect("IO_LOCAL_STANDIN_WAV can be read");
                let at = bytes.windows(4).position(|tag| tag == b"data").expect("a WAV file with a data part") + 8;
                bytes[at..].chunks_exact(2).map(|pair| i16::from_le_bytes([pair[0], pair[1]])).collect()
            }
            Err(_) => (0..5 * 16_000)
                .map(|k| {
                    if (16_000..48_000).contains(&k) {
                        (1000.0 * (2.0 * std::f64::consts::PI * 440.0 * k as f64 / 16_000.0).sin()) as i16
                    } else {
                        0
                    }
                })
                .collect(),
        };
        pcm.extend(std::iter::repeat_n(0i16, 2 * 16_000));
        let codec = SIM_AUDIO_CODEC.load(std::sync::atomic::Ordering::Relaxed);
        let boot = SIM_AUDIO_BOOT + (codec - 1) as u32 + if wearer { 2 } else { 0 };
        let picked: Option<fn(usize) -> bool> = if wearer { Some(|frame| (50..100).contains(&frame)) } else { None };
        let (ring, _) =
            io_local_desktop_sim::mic_reference::encode_picked(&pcm, boot, SIM_AUDIO_START_MS, codec, SIM_AUDIO_KBPS, picked);
        Self { ring, want: false, codec, boot, push: false, pusher: io_local_hal::mic_stream::Pusher::new() }
    }

    /// The same sound as finished blocks under another start's number.
    fn blocks(boot: u32) -> Vec<[u8; io_local_hal::mic_stream::BLOCK]> {
        use io_local_hal::mic_stream::{BLOCK, FRAME, FRAME_MS, Pipeline, Ring, Work};
        let pcm: Vec<i16> = (0..7 * 16_000)
            .map(|k| if (16_000..48_000).contains(&k) { (1000.0 * (2.0 * std::f64::consts::PI * 440.0 * k as f64 / 16_000.0).sin()) as i16 } else { 0 })
            .collect();
        let mut ring = Ring::new(Box::leak(vec![0u8; 96 * BLOCK].into_boxed_slice()), Box::leak(Box::new(Work::new())), 0);
        let mut pipeline = Pipeline::new(boot);
        for (at, frame) in pcm.chunks_exact(FRAME).enumerate() {
            let mut frame: [i16; FRAME] = frame.try_into().unwrap();
            pipeline.push(&mut frame, SIM_AUDIO_START_MS + at as u32 * FRAME_MS, &mut ring);
        }
        pipeline.stop(&mut ring);
        (ring.tail()..ring.head())
            .map(|seq| {
                let mut block = [0u8; BLOCK];
                ring.read(seq, 0, &mut block);
                block
            })
            .collect()
    }
}

impl DiagProvider for Provider {
    fn os_version(&self) -> &str {
        &self.version
    }

    // As the glasses take an update, short of writing it: in order, whole, and matching its hash.
    fn fast_ota_begin(&mut self, size: u32, _crc32: u32, sha256: &[u8; 32], out: &mut String<160>) {
        if size > 0xBE000 {
            let _ = out.push_str("{\"ok\":0,\"err\":\"bad_size\",\"max\":778240}");
            return;
        }
        self.update = Some((size, *sha256, Vec::new()));
        let _ = out.push_str("{\"ok\":1,\"max\":778240,\"chunk\":200,\"win\":8}");
    }

    fn fast_ota_data(&mut self, offset: u32, data: &[u8], want_ack: bool, out: &mut String<128>) -> bool {
        use core::fmt::Write as _;
        let Some((size, _, got)) = self.update.as_mut() else {
            let _ = out.push_str("{\"ok\":0,\"err\":\"not_active\"}");
            return true;
        };
        let have = got.len() as u32;
        if offset == have && have + data.len() as u32 <= *size {
            got.extend_from_slice(data);
            let have = got.len() as u32;
            if want_ack || have == *size {
                let _ = write!(out, "{{\"ok\":1,\"next\":{have}}}");
                return true;
            }
            false
        } else if offset < have {
            if want_ack {
                let _ = write!(out, "{{\"ok\":1,\"next\":{have}}}");
            }
            want_ack
        } else {
            let _ = write!(out, "{{\"ok\":0,\"next\":{have}}}");
            true
        }
    }

    fn fast_ota_commit(&mut self, out: &mut String<160>) -> Option<(u32, u32)> {
        let Some((size, sha256, got)) = self.update.take() else {
            let _ = out.push_str("{\"ok\":0,\"err\":\"not_active\"}");
            return None;
        };
        if got.len() as u32 != size {
            let _ = out.push_str("{\"ok\":0,\"err\":\"incomplete\"}");
            return None;
        }
        let mut hasher = io_local_bt::link_service::Sha256::new();
        hasher.update(&got);
        if hasher.finalize() != sha256 {
            let _ = out.push_str("{\"ok\":0,\"err\":\"sha256_mismatch\"}");
            return None;
        }
        self.version = "io-local updated".into();
        let _ = out.push_str("{\"ok\":1,\"flashing\":1}");
        None
    }

    fn write_boot_status_json(&mut self, out: &mut String<384>) {
        let _ = out.push_str("{\"host\":1}");
    }

    fn read_ram_log_chunk(&mut self, from: u32, buf: &mut [u8]) -> (usize, bool) {
        // A made-up log of 3000 numbered lines of which, as on the glasses, only the last 16000
        // bytes are kept: a read from before them starts at the oldest byte kept.
        let log: Vec<u8> = (0..3000).flat_map(|line| format!("[BT] line {line:04}\n").into_bytes()).collect();
        let from = (from as usize).clamp(log.len() - 16000, log.len());
        let size = buf.len().min(log.len() - from);
        buf[..size].copy_from_slice(&log[from..from + size]);
        (size, from + size < log.len())
    }

    fn write_telemetry_json(&mut self, out: &mut String<384>) {
        let _ = out.push_str("{\"host\":1}");
    }

    // The microphone stream: every block is there from the start, and it "captures" when told to.
    fn audio_control(&mut self, on: Option<bool>, json: &mut String<192>) -> bool {
        let wearer = self.wearer;
        let audio = self.audio.get_or_insert_with(|| SimAudio::new(wearer));
        if let Some(on) = on {
            audio.want = on;
        }
        io_local_hal::mic_stream::Status {
            want: audio.want,
            capturing: audio.want,
            why: "",
            boot: audio.boot,
            now_ms: SIM_AUDIO_START_MS + 60_000,
            tail: audio.ring.tail(),
            head: audio.ring.head(),
            lost: audio.ring.lost,
            overruns: 0,
            codec: audio.codec,
            push: audio.push,
            reader: 70,
            encoder: 20,
        }
        .write(json);
        // As the glasses: how the switches stand, once the phone has named one.
        let power = SIM_POWER.load(std::sync::atomic::Ordering::Relaxed);
        if power & 0x80 != 0 && json.ends_with('}') {
            json.pop();
            let _ = json.push_str(&format!(",\"pw\":{}}}", power & 0x7F));
        }
        true
    }

    fn power_switches(&mut self, slow_clock: Option<bool>, radio_sleep: Option<bool>) {
        use std::sync::atomic::Ordering::Relaxed;
        let mut power = SIM_POWER.load(Relaxed);
        if let Some(on) = slow_clock {
            power = (power & !1) | on as u8 | 0x80;
        }
        if let Some(on) = radio_sleep {
            power = (power & !8) | (on as u8) << 3 | 0x80;
        }
        SIM_POWER.store(power, Relaxed);
    }

    fn audio_push(&mut self, push: Option<bool>, boot: Option<u32>, ack: Option<u32>) {
        let wearer = self.wearer;
        let audio = self.audio.get_or_insert_with(|| SimAudio::new(wearer));
        if let Some(push) = push {
            if push != audio.push {
                audio.pusher.restart();
            }
            audio.push = push;
        }
        if let (Some(boot), Some(ack)) = (boot, ack) {
            if boot == audio.boot {
                audio.ring.ack(ack);
            }
        }
    }

    fn audio_read(
        &mut self,
        boot: u32,
        ack: u32,
        seq: u32,
        off: u32,
        json: &mut String<192>,
        data: &mut [u8; io_local_bt::MIC_CLIP_CHUNK],
    ) -> Option<usize> {
        let wearer = self.wearer;
        let audio = self.audio.get_or_insert_with(|| SimAudio::new(wearer));
        let capturing = audio.want;
        Some(io_local_hal::mic_stream::answer_read(
            &mut audio.ring,
            audio.boot,
            capturing,
            (boot, ack, seq, off),
            json,
            data,
        ))
    }

    // The compass's set-up, with the firmware's own steps and answer. The stand-in has a made-up
    // wearer and no clock: each time it is asked, a second has passed. While the glasses are
    // "turned in the hand" that second is ten readings all over a sphere; while a pose is
    // measured it is twenty readings of that pose, so a pose is over at the second asking after
    // it. The sensors are the head's own axes (ahead, left, up), the field 20 microtesla to the
    // north and 45 down, the glasses' own magnetism (-4.4, -21.3, 1.9). The lean (pose 6) is
    // held with a shaking head the first time it is asked, and so is not kept. Once the poses
    // have been forgotten (step 9), the wearer faces west the next time east is asked for and
    // east the next time west is, and gets them right after that.
    //
    // Anything else the phone may send (a calibration, the declination, the trim, the asking
    // for the heading) goes to the firmware's own `Setup::link`, and a second passes as for `{}`.
    fn compass_mark(&mut self, meta: &[u8], json: &mut String<192>, data: &mut String<400>) -> bool {
        use io_local_imu::mag_setup::{MARK_EVERY_MS, TUMBLE_EVERY_MS};
        let ask = self.compass.link(meta, self.compass_ms).step;
        const OWN: [f32; 3] = [-4.4, -21.3, 1.9];
        const NORTH: f32 = 20.0;
        const DOWN: f32 = 45.0;
        // What the sensors read facing `heading` degrees right of north, the nose down by
        // `down` and the head leant right by `lean` (only one of the two at a time, facing north).
        let reads = |heading: f32, down: f32, lean: f32| -> ([f32; 3], [f32; 3]) {
            let (h, d, l) = (heading.to_radians(), down.to_radians(), lean.to_radians());
            let (accel, field) = if down != 0.0 {
                ([-d.sin(), 0.0, d.cos()], [NORTH * d.cos() + DOWN * d.sin(), 0.0, NORTH * d.sin() - DOWN * d.cos()])
            } else if lean != 0.0 {
                ([0.0, l.sin(), l.cos()], [NORTH, -DOWN * l.sin(), -DOWN * l.cos()])
            } else {
                ([0.0, 0.0, 1.0], [NORTH * h.cos(), NORTH * h.sin(), -DOWN])
            };
            (accel, [field[0] + OWN[0], field[1] + OWN[1], field[2] + OWN[2]])
        };
        let pose = |code: u32, shake: f32| match code {
            1..=4 => reads((code - 1) as f32 * 90.0 + shake, 0.0, 0.0),
            5 => reads(0.0, 30.0 + shake, 0.0),
            _ => reads(0.0, 0.0, 20.0 + shake),
        };
        if let Some(code) = ask {
            if code == 6 {
                self.compass_lean_asked += 1;
            }
            self.compass_pose = code;
            if code == 9 {
                self.compass_wrong = [true, true];
            }
            for (at, (asked, faced)) in [(2, 4), (4, 2)].into_iter().enumerate() {
                if code == asked && core::mem::take(&mut self.compass_wrong[at]) {
                    self.compass_pose = faced;
                }
            }
        }
        let every_ms = self.compass.every_ms();
        if ask.is_none() && (every_ms == MARK_EVERY_MS || every_ms == TUMBLE_EVERY_MS) {
            for step in 0..1000 / every_ms {
                let at = (self.compass_ms / every_ms) as f32;
                let (accel, field) = if every_ms == TUMBLE_EVERY_MS {
                    // All over the sphere: round and round while tipping over and back.
                    let (round, tip) = (at * 0.83, (at * 0.11).sin() * 1.5);
                    let strength = (NORTH * NORTH + DOWN * DOWN).sqrt();
                    let field = [strength * tip.cos() * round.cos(), strength * tip.cos() * round.sin(), strength * tip.sin()];
                    ([0.0, 0.0, 1.0], [field[0] + OWN[0], field[1] + OWN[1], field[2] + OWN[2]])
                } else {
                    let shaking = self.compass_pose == 6 && self.compass_lean_asked == 1;
                    pose(self.compass_pose, if shaking { 15.0 * (step as f32 * 2.0).sin() } else { 0.0 })
                };
                let fed = self.compass.feed(self.compass_ms, field, accel);
                if fed.fit_due {
                    let fit = self.compass.samples().fit();
                    self.compass.set_fit(fit);
                }
                self.compass_ms += every_ms;
                if self.compass.every_ms() != every_ms {
                    break;
                }
            }
        } else if ask.is_none() {
            // Nothing going on: one reading where the wearer last stood.
            let (accel, field) = pose(if (1..=6).contains(&self.compass_pose) { self.compass_pose } else { 1 }, 0.0);
            let fed = self.compass.feed(self.compass_ms, field, accel);
            if fed.fit_due {
                let fit = self.compass.samples().fit();
                self.compass.set_fit(fit);
            }
            self.compass_ms += 1000;
        }
        self.compass.answer(self.compass_ms, [98.02, -64.67, -62.46], json, data);
        true
    }

    // Switched and asked after as on the glasses; the levels are made up.
    fn wearer(&mut self, on: Option<bool>, json: &mut String<192>) -> bool {
        use io_local_hal::mic_wearer::{Why, Window, answer};
        if let Some(on) = on
            && on != self.wearer
        {
            self.wearer = on;
            self.audio = None;
        }
        // It stands in for glasses whose channel order is proven: the marks come with the sound.
        answer(json, self.wearer, self.wearer, self.wearer, false, &Window::new(), Why::Fine);
        true
    }

    // Switched and asked after as on the glasses; there is no unit here, and it says it reads.
    fn mic_blocks(&mut self, on: Option<bool>, json: &mut String<192>) -> bool {
        self.mic_blocks = on.unwrap_or(self.mic_blocks);
        io_local_hal::mic_blocks::answer(json, self.mic_blocks, self.mic_blocks && !self.wearer, if self.mic_blocks && self.wearer { "two" } else { "" });
        true
    }

    // The kept record of the battery-powered chips, over made-up ones: asked one time after another, there
    // is none, one has just been taken, nothing differs, two chips differ and one does not answer. Lens must
    // never ask for a new one.
    fn held(&mut self, keep: bool, json: &mut String<192>, data: &mut [u8; io_local_bt::link_service::MIC_CLIP_CHUNK]) -> Option<usize> {
        use io_local_sensors::held::{BYTES, CHIPS, Place, Record, State, Told};
        if keep {
            let _ = json.push_str("{\"ok\":0,\"err\":\"asked to keep\"}");
            return Some(0);
        }
        let read = |changed: bool| {
            let mut record = Record::new();
            for chip in 0..CHIPS.len() {
                record.read_chip(chip, &mut |place| match place {
                    Place::Panel(_) if changed => None,
                    Place::Boost(2) if changed => Some(0x0F),
                    Place::Gauge(0, 0x01) if changed => Some(0),
                    Place::Gauge(_, 0x0B) => Some(0x7205),
                    Place::Pmu(reg) | Place::Gauge(_, reg) => Some(reg ^ 0x5A00),
                    Place::Panel(reg) | Place::Boost(reg) => Some(reg as u16),
                    Place::Stored(_) => Some(0x1234),
                });
            }
            record
        };
        let mut kept = read(false);
        let told = match self.held_asked {
            0 => Told::NOT_YET,
            1 => Told::only(State::Taken),
            n => Told::compared(&kept, &read(n > 2)),
        };
        told.answer(false, json).ok()?;
        self.held_asked += 1;
        if self.held_asked == 1 {
            return Some(0);
        }
        data[..BYTES].copy_from_slice(kept.sealed());
        Some(BYTES)
    }

    // The test of the extra memory, with the firmware's own conditions and answer. The shortest is
    // over by the second asking, and passes; there is no memory here.
    fn memory(&mut self, step: Option<u32>, json: &mut String<192>) -> bool {
        use io_local_hal::psram_trial::{self, Changed, Conditions, Found, Outcome, Why};
        let now = Conditions {
            since_start_ms: 100_000,
            latch: Some(true),
            updating: self.update.is_some(),
            folded: false,
            battery_pct: Some(80),
            warm: Some(false),
            // As with the setting "Extra memory" on and checked.
            kept: true,
        };
        let mut refused = None;
        if step == Some(psram_trial::CHECK_NOW) {
            if self.memory.parted() {
                self.memory_lies = false;
                self.memory.part(true);
            } else {
                refused = Some(Why::Order);
            }
        } else if let Some(number) = step {
            match psram_trial::off_time_ms(number).ok_or(Why::Order).and_then(|ms| self.memory.ask(&now).map(|()| ms)) {
                Ok(ms) => (self.memory_lies, self.memory_want_s) = (ms != 30_000, (ms / 1_000) as u32),
                Err(why) => refused = Some(why),
            }
        } else if self.memory.going() {
            if self.memory_lies {
                // A longer wait: the pattern lies there until it is asked for.
                self.memory.part(false);
            } else {
                self.memory.finish(Outcome::Passed);
            }
        }
        let found = Found { bad: None, changed: Changed::default(), off_s: 30, want_s: self.memory_want_s };
        self.memory.answer(&found, refused, json).is_ok()
    }

    // The same code the glasses answer with, over pretend chips.
    fn store_request(
        &mut self,
        kind: u32,
        meta: &[u8],
        json: &mut String<192>,
        data: &mut [u8; io_local_bt::store_backup::CHUNK],
    ) -> Option<usize> {
        if kind >= 24 {
            return Some(self.audio_request(kind, meta, json, data));
        }
        let store = self.store.as_ref()?;
        let identity = io_local_bt::store_backup::Identity {
            firmware: &self.version,
            nor_id: [0xC8, 0x63, 0x17],
            nor_second_id: Some([0xC8, 0x63, 0x17]),
            nor_layout: "venus-ota6-1.0.8.13",
            nand_id: [0xC8, 0x81, 0xC8],
            address: [0x02, 0x00, 0x00, 0x00, 0x00, 0x01],
            address_from_factory: true,
            psram_free: 3 << 20,
            font_bytes: 18 << 20,
            uptime_ms: 90_000,
            battery_pct: 80,
        };
        Some(io_local_bt::store_backup::handle(store, &identity, kind, meta, json, data))
    }
}

/// The pretend NAND chip as the audio store writes it: programming clears bits, erasing sets them.
impl io_local_bt::store_backup::audio::AudioChip for SimStore {
    fn erase(&mut self, block: u16) -> Result<(), io_local_bt::store_backup::audio::ChipFault> {
        assert!((467..=1003).contains(&block), "erase outside the audio store's blocks: {block}");
        for page in 0..64 {
            self.pages.remove(&(block as u32 * 64 + page));
        }
        Ok(())
    }

    fn program(&mut self, page: u32, data: &[u8; 2048]) -> Result<(), io_local_bt::store_backup::audio::ChipFault> {
        assert!((467 * 64..1004 * 64).contains(&page), "program outside the audio store's blocks: {page}");
        let cell = self.pages.entry(page).or_insert_with(|| (0, vec![0xFF; 2176]));
        for (old, new) in cell.1.iter_mut().zip(data) {
            *old &= *new;
        }
        Ok(())
    }

    fn read(&mut self, page: u32, col: u16, out: &mut [u8]) -> Result<bool, io_local_bt::store_backup::audio::ChipFault> {
        match self.pages.get(&page) {
            Some((0xFF, _)) => return Err(io_local_bt::store_backup::audio::ChipFault::Uncorrectable),
            Some((_, bytes)) => out.copy_from_slice(&bytes[col as usize..col as usize + out.len()]),
            None => out.fill(0xFF),
        }
        Ok(false)
    }
}

impl Provider {
    /// The storage test, status, forget, keep and read (kinds 24..=28), with the firmware's own
    /// logic on the pretend chip.
    fn audio_request(&mut self, kind: u32, meta: &[u8], json: &mut String<192>, data: &mut [u8; io_local_bt::store_backup::CHUNK]) -> usize {
        use core::fmt::Write;
        use io_local_bt::store_backup::audio::{self, AudioLog, BlockTest, PageCache, TestPhase};
        let no_writing = self.no_writing;
        let Some(store) = self.store.as_mut() else {
            let _ = write!(json, "{{\"ok\":1,\"done\":1,\"pass\":0,\"why\":\"the storage chip is locked or did not answer\",\"block\":0}}");
            return 0;
        };
        let get = |key: &str| io_local_bt::store_backup::json_u32(meta, key);
        let ring: Vec<u16> = (467..=1003).collect();
        let passed = self.audio_test.as_ref().is_some_and(|test| test.phase() == TestPhase::Passed);
        let (log, cache) = self.audio_log.get_or_insert_with(|| {
            let mut log = AudioLog::new(&ring);
            // As on the glasses: the last eight blocks are the dashboards' and the settings'.
            log.retire_from(io_local_storage::saved_log::DASH_FIRST);
            log.scan(store);
            (log, PageCache::new())
        });
        let _ = match kind {
            24 => {
                if get("again") == Some(1) && self.audio_test.as_ref().is_some_and(|test| test.finished()) {
                    self.audio_test = None;
                }
                let (dash, any) = (get("dash") == Some(1) && !store.area, get("any") == Some(1) && !log.kept());
                let test = self.audio_test.get_or_insert_with(|| {
                    let first = io_local_storage::saved_log::DASH_FIRST;
                    let blocks: Vec<u16> = ring.iter().copied().filter(|&block| if dash { (first..first + 4).contains(&block) } else { block < first }).collect();
                    let mut test = BlockTest::idle();
                    test.reset(&blocks, any);
                    test
                });
                let mut clock = 0u64;
                match test.step(store, &mut || {
                    clock += 400;
                    clock
                }) {
                    TestPhase::Passed => write!(json, "{{\"ok\":1,\"done\":1,\"pass\":1,\"block\":{},\"eraseUs\":{},\"programUs\":{},\"fixed\":0}}", test.block(), test.erase_us, test.program_us),
                    TestPhase::Failed(why, page) => write!(json, "{{\"ok\":1,\"done\":1,\"pass\":0,\"why\":\"{}\",\"block\":{},\"page\":{},\"tried\":{},\"id\":\"C881C8\"}}", why, test.block(), page, test.tries),
                    phase => write!(json, "{{\"ok\":1,\"done\":0,\"phase\":\"{}\",\"block\":{},\"page\":{}}}", phase.name(), test.block(), test.page()),
                }
            }
            25 => {
                let counts = log.counts();
                write!(json, "{{\"ok\":1,\"chip\":1,\"tested\":{},\"blocks\":{},\"used\":{},\"bad\":0,\"written\":{},\"lost\":0,\"erases\":{},\"fixed\":0,\"first\":{},\"end\":{}}}",
                    (log.kept() || passed) as u8, counts.blocks, counts.used, counts.written, counts.erases, log.oldest().unwrap_or(log.end()), log.end())
            }
            26 => {
                cache.clear();
                let done = !log.kept() || log.counts().used == 0 || log.forget(store).unwrap_or(false);
                write!(json, "{{\"ok\":1,\"done\":{}}}", done as u8)
            }
            27 => {
                let (mut done, mut why) = (true, "");
                match get("set") {
                    Some(1) if log.kept() => {}
                    Some(1) if !passed => why = "the storage test has not passed since the glasses were switched on",
                    Some(1) => {
                        // The takeover: stock's two root blocks go, the mark comes.
                        for page in 465 * 64..467 * 64 {
                            store.pages.remove(&page);
                        }
                        // What an earlier start of the glasses recorded while the phone was away:
                        // the stand-in's sound again, under another start's number, with the
                        // phone's clock set 200 s into that start.
                        log.set_wall(200_000, SIM_STORED_WALL0_S + 200, 0);
                        log.mark(store).expect("the mark");
                        store.area = true;
                        let blocks = SimAudio::blocks(SIM_STORED_BOOT);
                        for block in &blocks {
                            log.append(store, block).expect("room for the stand-in's stored sound");
                        }
                    }
                    Some(_) => {
                        cache.clear();
                        done = !log.kept() || log.unmark(store);
                    }
                    None if get("take") == Some(1) && !store.area => {
                        if passed {
                            for page in 465 * 64..467 * 64 {
                                store.pages.remove(&page);
                            }
                            store.area = true;
                        } else {
                            why = "the storage test has not passed since the glasses were switched on";
                        }
                    }
                    None => {}
                }
                if why.is_empty() {
                    write!(json, "{{\"ok\":1,\"keep\":{},\"done\":{},\"tested\":{},\"chip\":1,\"area\":{},\"dash\":4,\"not\":\"\",\"id\":\"C881C8\"}}", log.kept() as u8, done as u8, (passed || log.kept()) as u8, store.area as u8)
                } else {
                    write!(json, "{{\"ok\":1,\"keep\":{},\"done\":1,\"why\":\"{}\"}}", log.kept() as u8, why)
                }
            }
            28 => {
                let acked = get("ack").map(|below| {
                    if no_writing {
                        return Err(());
                    }
                    cache.clear();
                    Ok(log.acknowledge(store, below))
                });
                if let Some(wall) = get("ws") {
                    log.set_wall(300_000, wall, get("wm").unwrap_or(0) as u16);
                }
                let size = audio::answer_read(log, store, cache, get("c").unwrap_or(0), get("off").unwrap_or(0), json, data);
                if let Some(result) = acked {
                    io_local_storage::audio_ack::add(json, &result);
                }
                return size;
            }
            _ => write!(json, "{{\"ok\":0,\"err\":\"unsupported\"}}"),
        };
        0
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() % 2 != 0 {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

fn hex(bytes: &[u8]) -> std::string::String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The time and the alarms, as the firmware's `clock.rs` joins them, with no calendar.
#[derive(Default)]
struct SimClock {
    clock: io_local_app_sdk::clock::Clock,
    alarms: io_local_app_sdk::alarms::Alarms,
}

impl SimClock {
    /// What the phone says about either. False if it is about neither.
    fn message(&mut self, message: &SystemMessage, up_ms: u32, link: &mut LinkService, out: &mut impl Write) -> bool {
        let up = up_ms as u64;
        match message {
            SystemMessage::ClockSync(time) => drop(self.clock.set_local(time, up)),
            SystemMessage::TimeSync(sync) => {
                let before = self.clock.zone;
                if self.clock.utc(up).is_some() && before.offset_at(sync.utc) != sync.zone.offset_at(sync.utc) {
                    self.alarms.zone_changed(sync.utc);
                }
                self.clock.set(sync.utc, sync.ms, sync.zone, up);
            }
            SystemMessage::Alarms(ask) => self.take(ask, up_ms, link, out),
            _ => return false,
        }
        true
    }

    fn take(&mut self, ask: &AlarmsMessage, up_ms: u32, link: &mut LinkService, out: &mut impl Write) {
        self.alarms.take(ask, self.clock.utc(up_ms as u64));
        self.say(up_ms, link, out);
    }

    fn say(&self, up_ms: u32, link: &mut LinkService, out: &mut impl Write) {
        let told = AlarmsMessage::Told(self.alarms.told(self.clock.utc(up_ms as u64).is_some(), true));
        let (mut body, mut frame) = ([0u8; 128], [0u8; MAX_LINK_REPLY_BYTES]);
        let len = SystemMessage::Alarms(told).encode(&mut body).unwrap();
        let sequence = link.next_sequence();
        if let Ok(n) = rnlink::encode_data_frame(sequence, Business::System, false, &body[..len], &mut frame) {
            writeln!(out, "N {}", hex(&frame[..n])).unwrap();
        }
    }

    /// As `clock::tell`: into the shell, once the time is known.
    fn tell(&self, up_ms: u32, shell: &mut IoLocalShell) {
        let up = up_ms as u64;
        let Some(time) = self.clock.local(up) else { return };
        let next = self.clock.utc(up).and_then(|utc| self.alarms.next(utc, &self.clock.zone));
        let next = next.map(|due| io_local_protocol::time::civil(self.clock.zone.local(due))).map(|due| due.hour as u16 * 60 + due.minute as u16);
        shell.set_clock(Some(time), self.clock.ms(up));
        shell.set_alarms(self.alarms.rings(), next, self.alarms.missed());
    }
}

fn send_action(action: &io_local_app_sdk::DashboardAction, link: &mut LinkService, out: &mut impl Write) {
    let mut body = [0u8; 128];
    let len = io_local_bt::dashboard_wire::encode_action(action.kind.wire_name(), action.index, action.rev, action.arg, &mut body).unwrap();
    let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
    let n = rnlink::encode_data_frame(link.next_sequence(), Business::AppUpdate, false, &body[..len], &mut frame).unwrap();
    writeln!(out, "N {}", hex(&frame[..n])).unwrap();
}

thread_local! {
    /// Who the notifications of the pretend phone are from, as it writes them.
    static SENDERS: std::cell::RefCell<Vec<io_local_bt::ancs::PhoneNotification>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The to-do list and what was added to it, as the firmware's `todo_list.rs` does.
fn todo_round(dashboards: &mut Dashboards, store: Option<&mut SimStore>, shell: &IoLocalShell, up_ms: u32, link: &mut LinkService, out: &mut impl Write) {
    use io_local_app_dashboard::{Keeping, YEAR_2020, keep_list, list_keeping, load_list};
    use io_local_storage::dash_log::TODO_LIST;
    if let Some(add) = io_local_app_dashboard::late_add() {
        let mut body = [0u8; 128];
        let len = io_local_bt::dashboard_wire::encode_add(add.tag, add.at, &mut body).unwrap();
        let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
        let n = rnlink::encode_data_frame(link.next_sequence(), Business::AppUpdate, false, &body[..len], &mut frame).unwrap();
        writeln!(out, "N {}", hex(&frame[..n])).unwrap();
    }
    let sys = shell.system();
    let time = io_local_protocol::system::ClockSync { year: sys.year, month: sys.month, day: sys.day, weekday: 0, hour: sys.hour, minute: sys.minute, second: sys.second };
    let clock = io_local_protocol::time::seconds(&time).filter(|_| sys.clock_known).map_or(0, |count| count.saturating_sub(YEAR_2020));
    if dashboards.early {
        return;
    }
    dashboards.with(store, |_, shelf| {
        while list_keeping(up_ms) != Keeping::Nothing {
            if list_keeping(up_ms) == Keeping::Load { load_list(shelf, TODO_LIST, clock) } else { keep_list(shelf, TODO_LIST, clock) }
        }
    });
}

/// Send what the shell wants sent to the phone, as `send_ble_outbound` does on the device.
fn send_outbound(shell: &mut IoLocalShell, clock: &mut SimClock, up_ms: u32, link: &mut LinkService, out: &mut impl Write) {
    let shell_head = shell.system().imu_pitch_x10;
    for outbound in shell.drain_outbound().iter() {
        let mut body = [0u8; 128];
        let (business, encoded) = match outbound {
            ShellOutbound::SyncSettings(sync) => (
                Business::System,
                SystemMessage::SettingsSync(*sync).encode(&mut body).ok(),
            ),
            ShellOutbound::AnswerAlarm { stop } => {
                clock.take(if *stop { &AlarmsMessage::Stop } else { &AlarmsMessage::Snooze }, up_ms, link, out);
                clock.tell(up_ms, shell);
                continue;
            }
            ShellOutbound::TellAlertRules(rules) => {
                let told = io_local_protocol::alerts::AlertRulesMessage::Told { rules: *rules, head: Some(shell_head) };
                (Business::System, SystemMessage::AlertRules(told).encode(&mut body).ok())
            }
            ShellOutbound::TellOwnSettings(own) => (Business::System, SystemMessage::OwnSettings(*own).encode(&mut body).ok()),
            ShellOutbound::SendDashboardAction(action) => (
                Business::AppUpdate,
                io_local_bt::dashboard_wire::encode_action(
                    action.kind.wire_name(),
                    action.index,
                    action.rev,
                    action.arg,
                    &mut body,
                )
                .ok(),
            ),
            // The phone says at once whom it is from, as `main.rs` hears it from its notification service.
            ShellOutbound::Reply { uid, .. } => {
                let from = SENDERS.with_borrow(|all| all.iter().find(|one| one.uid == *uid).cloned());
                if !from.is_some_and(|from| io_local_app_dashboard::reply_from(&from)) {
                    continue;
                }
                let mut body = [0u8; 224];
                let len = io_local_app_dashboard::reply_frame(&mut body);
                let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
                let n = rnlink::encode_data_frame(link.next_sequence(), Business::AppUpdate, false, &body[..len], &mut frame).unwrap();
                writeln!(out, "N {}", hex(&frame[..n])).unwrap();
                continue;
            }
            ShellOutbound::SendMark(mark) => (Business::AppUpdate, io_local_bt::dashboard_wire::encode_mark(mark.at, mark.age_s, &mut body).ok()),
            ShellOutbound::SendHosted(reply) => (Business::NativeAppData, reply.encode(&mut body).ok()),
            ShellOutbound::SendPrompter(place) => {
                let place = place.encode();
                body[..place.len()].copy_from_slice(&place);
                (Business::NativeAppData, Some(place.len()))
            }
            ShellOutbound::PushGlassesStatus(status) => {
                (Business::System, SystemMessage::GlassesStatus(*status).encode(&mut body).ok())
            }
            _ => continue,
        };
        let Some(len) = encoded else { continue };
        let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
        let sequence = link.next_sequence();
        if let Ok(n) = rnlink::encode_data_frame(sequence, business, false, &body[..len], &mut frame) {
            writeln!(out, "N {}", hex(&frame[..n])).unwrap();
        }
    }
}

/// The teleprompter's scripts, as the firmware's `prompter.rs` joins them: the desk, and the
/// dashboards' store. As there, the page gets what it asks for once a round of the display.
fn prompter_round(desk: &mut io_local_app_prompter::desk::Desk, dashboards: &mut Dashboards, store: Option<&mut SimStore>, apps: &mut IoLocalAppSet) -> Vec<io_local_app_prompter::desk::Answer> {
    let (early, stocks) = (dashboards.early, store.as_ref().is_some_and(|store| !store.area));
    dashboards.with(store, |_, shelf| {
        let mut said = Vec::new();
        for _ in 0..2 {
            apps.prompter.look(desk);
            while desk.waits() && !early {
                if stocks {
                    said.extend(desk.cannot());
                    continue;
                }
                said.extend(desk.work(shelf).unwrap_or_default());
            }
        }
        while apps.prompter.loads() {
            apps.prompter.load(desk, shelf);
        }
        said
    })
}

/// The teleprompter in words: the list with the chosen script marked, or how the page stands and
/// the line to read.
fn prompter_words(apps: &IoLocalAppSet) -> std::string::String {
    let app = &apps.prompter;
    match app.open_slot() {
        Some(slot) => {
            let (line, words) = app.line();
            format!("Prompter open={slot} {} wpm={} line={line}\n{words}\n", match app.following() {
                Some(true) => "following",
                Some(false) => "waiting",
                None if app.running() => "scrolling",
                None => "by hand",
            }, app.wpm())
        }
        None => app.listed().fold("Prompter list\n".into(), |text, (name, chosen)| format!("{text}{}{name}\n", if chosen { "> " } else { "  " })),
    }
}

/// Dashboards made in Lens, as the firmware's `dash.rs` joins them: the desk, its store in
/// blocks 996 to 999 of the pretend chip, and the choice as saved.
struct Dashboards {
    desk: io_local_layout::link::Desk,
    log: io_local_storage::dash_log::DashLog,
    /// The chip, when the pretend one with the audio store is not there.
    spare: SimStore,
    saved: [u8; 2],
    seen: u8,
    /// The chip may not be written yet, as in the first 75 seconds.
    early: bool,
}

impl Dashboards {
    fn new() -> Self {
        Self {
            desk: io_local_layout::link::Desk::new(),
            log: io_local_storage::dash_log::DashLog::new(),
            spare: SimStore { nor: Vec::new(), pages: Default::default(), area: true },
            saved: [0; 2],
            seen: 0,
            early: false,
        }
    }

    fn with<R>(&mut self, store: Option<&mut SimStore>, work: impl FnOnce(&mut io_local_layout::link::Desk, &mut io_local_storage::dash_log::Shelf<'_>) -> R) -> R {
        let reserve = io_local_storage::saved_log::Reserve { usable: [true; 4], held: [false; 4] };
        let chip = store.unwrap_or(&mut self.spare);
        work(&mut self.desk, &mut io_local_storage::dash_log::Shelf { log: &mut self.log, chip, reserve, scratch: &mut [0; 2048] })
    }

    /// The glasses start. `hung`: the last run ended while a made dashboard was drawn.
    fn start(&mut self, mut store: Option<&mut SimStore>, hung: bool) -> [io_local_layout::link::Turn; 2] {
        let _ = (io_local_app_dashboard::made::choose(None), io_local_app_dashboard::made::preview(None, 0));
        (self.desk, self.log) = (io_local_layout::link::Desk::new(), io_local_storage::dash_log::DashLog::new());
        let saved = self.saved;
        let first = self.with(store.as_deref_mut(), |desk, shelf| {
            shelf.log.mount(shelf.chip, shelf.reserve);
            desk.start(shelf, saved, hung)
        });
        [first, self.with(store, |desk, shelf| desk.work(shelf).unwrap_or_default())]
    }

    fn act(&mut self, turn: io_local_layout::link::Turn, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, link: &mut LinkService, out: &mut impl Write) {
        use io_local_app_dashboard::made;
        use io_local_layout::link::Show;
        if let Some(choice) = turn.save {
            self.saved = choice;
        }
        match turn.show {
            Show::AsItIs => Ok(()),
            Show::Preview(page) => {
                shell.show_home(!made::previewing(), apps);
                made::preview(Some(self.desk.held()), page)
            }
            Show::PreviewOver => made::preview(None, 0),
            Show::Chosen => made::choose(Some(self.desk.held())),
            Show::BuiltIn => made::preview(None, 0).and(made::choose(None)),
        }
        .expect("the desk checked it");
        if let Some(say) = turn.say {
            shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(io_local_shell::own_card_toast("Dashboard", say.words(), 8_000)));
        }
        if turn.tell {
            for part in 0..2 {
                send_dashboards(&self.desk.state(part), link, out);
            }
        }
        let sys = shell.system_mut();
        sys.dashboard = self.desk.home();
        sys.dashboards = self.desk.state(0)[9];
        sys.dashboard_name.clear();
        let _ = sys.dashboard_name.push_str(self.desk.info(sys.dashboard).map_or("", |info| info.name()));
        self.seen = sys.dashboard;
    }

    /// Everything that is to be stored or fetched, and what was chosen in the settings.
    fn settle(&mut self, mut store: Option<&mut SimStore>, now_ms: u32, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, link: &mut LinkService, out: &mut impl Write) {
        if shell.system().dashboard != self.seen {
            let turn = self.desk.choose(shell.system().dashboard).unwrap_or_default();
            self.act(turn, shell, apps, link, out);
        }
        let turn = self.desk.tick(now_ms);
        if turn != Default::default() {
            self.act(turn, shell, apps, link, out);
        }
        let stocks = store.as_ref().is_some_and(|store| !store.area);
        while self.desk.waits() && !(self.early && self.desk.writes()) {
            if stocks && self.desk.writes() {
                let turn = self.desk.cannot();
                self.act(turn, shell, apps, link, out);
                continue;
            }
            let turn = self.with(store.as_deref_mut(), |desk, shelf| desk.work(shelf)).unwrap_or_default();
            self.act(turn, shell, apps, link, out);
        }
    }
}

/// The firmware's own mirror, fed with the pictures the shell draws. Its clock is the stand-in's,
/// so frames are made only as `T` lets time pass, and one after a command that changed something.
struct SimMirror {
    mirror: Box<io_local_protocol::mirror::Mirror>,
    frame: Box<io_local_protocol::mirror::Frame>,
    picture: Vec<u8>,
    trouble: std::string::String,
    connected: bool,
}

impl SimMirror {
    fn around(&self, ms: u32, shell: &IoLocalShell) -> io_local_protocol::mirror::Around {
        io_local_protocol::mirror::Around {
            ms,
            settled: self.trouble != "early",
            link: self.connected.then_some(1),
            update: false,
            folded: self.trouble == "folded",
            battery: Some(if self.trouble == "low" { 14 } else { 80 }),
            heat: self.trouble == "hot",
            dark: !shell.should_power_display(),
        }
    }

    fn say(&mut self, body: &[u8], link: &mut LinkService, out: &mut impl Write) {
        let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
        let sequence = link.next_sequence();
        if let Ok(n) = rnlink::encode_data_frame(sequence, Business::NativeAppData, false, body, &mut frame) {
            writeln!(out, "N {}", hex(&frame[..n])).unwrap();
        }
    }

    /// As `message` in the firmware's `mirror.rs`.
    fn message(&mut self, payload: &[u8], ms: u32, shell: &mut IoLocalShell, link: &mut LinkService, out: &mut impl Write) {
        use io_local_protocol::mirror::{Ask, Why};
        let around = self.around(ms, shell);
        let why = match Ask::read(payload) {
            Some(Ask::Start { minutes, fps }) => self.mirror.start(minutes, fps, &around).err(),
            Some(Ask::Stop) => Some(Why::Asked),
            Some(ask) => {
                self.mirror.heard(ms);
                if ask == Ask::Key {
                    self.mirror.key();
                }
                return;
            }
            None => return,
        };
        if why.is_some() {
            self.mirror.stop();
        }
        shell.system_mut().mirroring = self.mirror.is_on();
        let state = self.mirror.state(ms, why);
        self.say(&state, link, out);
    }

    fn draw(&mut self, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, backend: &mut Option<io_local_desktop_sim::SoftBackend>) {
        let backend = backend.get_or_insert_with(drawing);
        io_local_desktop_sim::scenes::render_mono(shell, apps, backend);
        let level = |light: u8| ((light as u16 + 8) / 17) as u8;
        self.picture = backend.pixels().chunks_exact(2).map(|two| level(two[0]) << 4 | level(two[1])).collect();
    }

    fn step(&mut self, ms: u32, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, backend: &mut Option<io_local_desktop_sim::SoftBackend>, link: &mut LinkService, out: &mut impl Write) {
        use io_local_protocol::mirror::{Picture, ROW};
        if !self.mirror.is_on() {
            return;
        }
        let state = match self.mirror.look(&self.around(ms, shell)) {
            Ok(tell) => tell.then(|| self.mirror.state(ms, None)),
            Err(why) => Some(self.mirror.state(ms, Some(why))),
        };
        shell.system_mut().mirroring = self.mirror.is_on();
        if let Some(state) = state {
            self.say(&state, link, out);
        }
        if shell.should_power_display() && (shell.needs_render(apps) || self.picture.is_empty()) {
            self.draw(shell, apps, backend);
            self.mirror.drew();
        }
        if !self.picture.is_empty() && shell.should_power_display() {
            self.mirror.make(&mut self.frame, ms, Picture { bytes: &self.picture, first: 0, stride: ROW, down: 0 }, || false);
        }
        let mut piece = [0u8; 234];
        loop {
            let len = self.mirror.piece(&self.frame, &mut piece);
            if len == 0 {
                break;
            }
            self.mirror.sent(len);
            self.say(&piece[..len], link, out);
        }
    }
}

fn drawing() -> io_local_desktop_sim::SoftBackend {
    let font = std::env::var_os("IO_LOCAL_TEST_FONT").unwrap_or_else(|| "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc".into());
    io_local_desktop_sim::SoftBackend::with_font_path(Some(std::path::Path::new(&font))).unwrap_or_else(|_| io_local_desktop_sim::SoftBackend::without_font())
}

fn send_dashboards(body: &[u8], link: &mut LinkService, out: &mut impl Write) {
    let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
    let sequence = link.next_sequence();
    if let Ok(n) = rnlink::encode_data_frame(sequence, Business::NativeAppData, false, body, &mut frame) {
        writeln!(out, "N {}", hex(&frame[..n])).unwrap();
    }
}

/// The hosted app's screen in words: the list of apps with the chosen one marked, or the open
/// app's texts in the order they are drawn.
fn hosted_words(apps: &IoLocalAppSet) -> std::string::String {
    use io_local_protocol::hosted::{Op, Ops};
    let host = &apps.hosted;
    let mut text = match host.open_session() {
        Some((session, rev)) => format!("Hosted open session={session} rev={rev}\n"),
        None => std::string::String::from("Hosted list\n"),
    };
    if let Some(frame) = host.frame() {
        for op in Ops::new(frame) {
            if let Op::Text { text: words, .. } | Op::Numerals { text: words, .. } = op {
                text.push_str(words);
                text.push('\n');
            }
        }
    } else if host.open_session().is_none() {
        for (at, name) in host.offered().enumerate() {
            text.push_str(if at == host.selected() { "> " } else { "  " });
            text.push_str(name);
            text.push('\n');
        }
    }
    text
}

fn main() {
    let mac_arg = std::env::args().nth(1).unwrap_or_else(|| "020000000001".into());
    let mac: [u8; 6] = unhex(&mac_arg).and_then(|v| v.try_into().ok()).expect("MAC: 12 hex digits");

    let mut link = LinkService::new("io-local", mac);
    let mut decoder: FrameDecoder<1024> = FrameDecoder::new();
    let mut provider = Provider {
        store: SimStore::load(),
        audio_test: None,
        audio_log: None,
        no_writing: false,
        compass: io_local_imu::mag_setup::Setup::new(),
        compass_ms: 0,
        compass_pose: 0,
        compass_lean_asked: 0,
        compass_wrong: [false, false],
        memory: io_local_hal::psram_trial::Trial::new(),
        memory_lies: false,
        memory_want_s: 0,
        held_asked: 0,
        wearer: false,
        mic_blocks: false,
        update: None,
        version: "io-local 0.1.0".into(),
        audio: None,
    };
    let mut apps = IoLocalAppSet::new();
    let mut shell = IoLocalShell::new_active(&mut apps);
    // As on the glasses: the dashboard is home, and the app menu is one press from it.
    shell.set_home(io_local_app_sdk::AppId::Dashboard, &mut apps);
    // The extra memory checked and ready.
    shell.system_mut().extra_memory_note = 1;
    let _ = shell.drain_outbound();
    // How long the glasses have been running: it moves only when `T` says time passes.
    let mut uptime_ms = 0u32;
    let mut stream = io_local_protocol::hosted_motion::MotionStream::default();
    let mut samples = [0u8; io_local_protocol::hosted_motion::SAMPLES_BYTES];
    let mut backend = None;
    let mut mirror = SimMirror { mirror: Box::default(), frame: Box::new([0; io_local_protocol::mirror::FRAME_MAX]), picture: Vec::new(), trouble: "fine".into(), connected: true };
    let mut clock = SimClock::default();
    let mut dashboards = Dashboards::new();
    dashboards.start(provider.store.as_mut(), false);
    let mut scripts = io_local_app_prompter::desk::Desk::new();
    dashboards.with(provider.store.as_mut(), |_, shelf| scripts.start(shelf));

    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let (command, rest) = line.split_at(line.len().min(1));
        match command {
            "W" => {
                let Some(bytes) = unhex(rest) else {
                    writeln!(out, "E bad hex").unwrap();
                    continue;
                };
                if decoder.push(&bytes).is_err() {
                    decoder.reset();
                    writeln!(out, "E rx overflow").unwrap();
                }
                loop {
                    let mut payload = [0u8; 512];
                    let mut ack = [0u8; 16];
                    let mut reply = [0u8; MAX_LINK_REPLY_BYTES];
                    // A link like a good real one.
                    *link.speed.facts_mut() = io_local_bt::link_speed::LinkFacts {
                        mtu: 247, interval: 12, latency: 0, timeout: 600,
                        tx_octets: 251, tx_time: 2120, rx_octets: 251, rx_time: 2120,
                        tx_phy: 2, rx_phy: 2, credits: 8,
                    };
                    let outcome = match decoder.next_frame(&mut payload) {
                        Ok(Some(frame)) => link.handle_frame(&frame, 247, &mut provider, &mut ack, &mut reply),
                        Ok(None) => break,
                        Err(rnlink::RnLinkError::BufferTooSmall) => {
                            writeln!(out, "E dropped oversized frame").unwrap();
                            continue;
                        }
                        Err(_) => continue,
                    };
                    if outcome.ack_len > 0 {
                        writeln!(out, "N {}", hex(&ack[..outcome.ack_len])).unwrap();
                    }
                    if outcome.reply_len > 0 {
                        writeln!(out, "N {}", hex(&reply[..outcome.reply_len])).unwrap();
                    }
                    match outcome.event {
                        Some(BleAppEvent::DashboardSync { field: io_local_bt::dashboard_wire::FIELD_MARKED, value, .. }) => {
                            if let Some(at) = io_local_bt::dashboard_wire::marked(value.as_slice()) {
                                shell.mark_taken(at);
                            }
                        }
                        Some(BleAppEvent::DashboardSync { field, index, count, rev, value }) => {
                            // As the firmware does: a card, a task or a reminder gets a banner.
                            if let Some(banner) = io_local_app_dashboard::update_for_banner(field, index, count, rev, value.as_slice()) {
                                shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(io_local_shell::own_card_toast(
                                    banner.title,
                                    banner.words.as_str(),
                                    banner.ms,
                                )));
                            }
                            if let Some(agents) = io_local_app_dashboard::board().has_agents() {
                                shell.system_mut().agents = agents;
                            }
                        }
                        Some(BleAppEvent::AppMessage { business: Business::System, payload }) => {
                            if let Ok(message) = SystemMessage::decode(payload.as_slice()) {
                                if clock.message(&message, uptime_ms, &mut link, &mut out) {
                                    clock.tell(uptime_ms, &mut shell);
                                } else {
                                    shell.on_system_message(message, &mut apps);
                                }
                            }
                        }
                        Some(BleAppEvent::AppMessage { business: Business::NativeAppData, payload }) if payload.as_slice().starts_with(&io_local_layout::link::HEAD) => {
                            if let [_, _, io_local_layout::link::LIST, part, ..] = *payload.as_slice() {
                                send_dashboards(&dashboards.desk.state(part), &mut link, &mut out);
                            } else {
                                let (answer, turn) = dashboards.desk.take(payload.as_slice(), uptime_ms);
                                if let Some(answer) = answer {
                                    send_dashboards(&answer.encode(), &mut link, &mut out);
                                }
                                dashboards.act(turn, &mut shell, &mut apps, &mut link, &mut out);
                                dashboards.settle(provider.store.as_mut(), uptime_ms, &mut shell, &mut apps, &mut link, &mut out);
                            }
                        }
                        Some(BleAppEvent::AppMessage { business: Business::NativeAppData, payload }) if payload.as_slice().starts_with(&io_local_protocol::mirror::HEAD) => {
                            mirror.message(payload.as_slice(), uptime_ms.wrapping_add(100_000), &mut shell, &mut link, &mut out);
                        }
                        Some(BleAppEvent::AppMessage { business: Business::NativeAppData, payload }) if payload.as_slice().starts_with(&[1, 7, io_local_app_prompter::desk::LIST]) => {
                            send_dashboards(&scripts.state(payload.as_slice().get(3).copied().unwrap_or(0)), &mut link, &mut out);
                        }
                        Some(BleAppEvent::AppMessage { business: Business::NativeAppData, payload }) if let Ok(answer) = scripts.take(payload.as_slice()) => {
                            for answer in answer.into_iter().chain(prompter_round(&mut scripts, &mut dashboards, provider.store.as_mut(), &mut apps)) {
                                send_dashboards(&answer.encode(), &mut link, &mut out);
                            }
                        }
                        Some(BleAppEvent::AppMessage { business: Business::NativeAppData, payload }) => {
                            if let Ok(message) = io_local_protocol::AppPayload::decode(payload.as_slice()) {
                                shell.on_app_payload(&message, &mut apps);
                            }
                        }
                        _ => {}
                    }
                    send_outbound(&mut shell, &mut clock, uptime_ms, &mut link, &mut out);
                    // Blocks a phone asked to be sent go behind the answer, as the listening
                    // task queues them on the glasses: here at most 64 pieces to a write.
                    if let Some(audio) = provider.audio.as_mut().filter(|audio| audio.push) {
                        let mut piece = [0u8; 234];
                        for _ in 0..64 {
                            let len = audio.pusher.piece(&audio.ring, &mut piece);
                            if len == 0 {
                                break;
                            }
                            audio.pusher.sent(&audio.ring, len);
                            let business = Business::Other(io_local_hal::mic_stream::PUSH_BUSINESS);
                            let sequence = link.next_sequence();
                            if let Ok(n) = rnlink::encode_data_frame(sequence, business, false, &piece[..len], &mut reply) {
                                writeln!(out, "N {}", hex(&reply[..n])).unwrap();
                            }
                        }
                    }
                }
            }
            "I" => {
                use ShellInput::{CrownRotate as Turn, CrownShortPress as Press};
                // The words that go somewhere do it as the wearer would, from wherever the
                // glasses are: first home, then a press for the app menu, so many items along,
                // and a press.
                let word = rest.trim();
                let inputs: &[ShellInput] = match word {
                    "open" | "home" => &[],
                    "todos" => &[Press, Turn(1), Press],
                    "live" => &[Press, Turn(2), Press],
                    // Only where the menu has it, and then the day is one further.
                    "agents" if shell.system().agents => &[Press, Turn(4), Press],
                    "day" if shell.system().agents => &[Press, Turn(5), Press],
                    "day" => &[Press, Turn(4), Press],
                    // What the app menu has no item for: on the resting dashboard, a turn of
                    // the crown past the to-dos that have a row (done below, as many as it takes).
                    "more" => &[],
                    "apps" => &[Press, Turn(-4), Press],
                    "prompter" => &[Press, Turn(-3), Press],
                    // Its Navigation page, as on the glasses: with no demonstration drive (done below).
                    "map" | "speed" | "end" | "find" | "travel" => &[],
                    "double" => &[ShellInput::CrownFirstPress, ShellInput::CrownDoubleClick],
                    "shake" => &[ShellInput::ShakeSleep],
                    "wake" => &[ShellInput::WakeGesture],
                    "nod" => &[ShellInput::NodConfirm],
                    // Looked for only while the app in front asked, as in the firmware.
                    "glance" if apps.hosted.motion_events() & io_local_protocol::hosted::GLANCES_UP != 0 => &[ShellInput::GlanceUp],
                    "glance" => &[],
                    // Held well past the charge ring's time (below).
                    "long" => &[ShellInput::CrownLongPressStart],
                    "up" => &[Turn(-1)],
                    "down" => &[Turn(1)],
                    "press" => &[Press],
                    // A click that begins a turn, as the crown's own sensor tells it.
                    "turn" => &[ShellInput::CrownTurnBegins, Turn(1)],
                    "tap" => &[ShellInput::TempleTap],
                    // Two quick taps, and quiet after them (below): the moment is marked.
                    "mark" => &[],
                    "fold" => &[ShellInput::TempleFolded(true)],
                    "unfold" => &[ShellInput::TempleFolded(false)],
                    _ => {
                        writeln!(out, "E unknown input").unwrap();
                        &[]
                    }
                };
                if matches!(word, "open" | "home" | "todos" | "live" | "agents" | "day" | "more" | "apps" | "prompter") {
                    let on_dashboard = shell.active_app() == io_local_app_sdk::AppId::Dashboard;
                    if !on_dashboard {
                        // From another app: the menu, which opens on the dashboard.
                        shell.open_menu(&mut apps);
                        shell.tick(0.05, &mut apps);
                        shell.handle_input(Press, &mut apps);
                        shell.tick(0.05, &mut apps);
                    } else if word == "open" {
                        // As after a restart of the glasses: the dashboard is entered afresh.
                        shell.open_menu(&mut apps);
                        shell.tick(0.05, &mut apps);
                        shell.handle_input(Press, &mut apps);
                        shell.tick(0.05, &mut apps);
                    } else if apps.dashboard().view() != io_local_app_dashboard::View::Glance {
                        // From one of the dashboard's own pages: a long press of the crown. (On the
                        // list of notifications it would clear them: a page further first.)
                        if apps.dashboard().view() == io_local_app_dashboard::View::Notices {
                            shell.handle_input(Press, &mut apps);
                        }
                        // With none kept, the press was already the way home, and holding the
                        // crown there would put the display to sleep.
                        if apps.dashboard().view() != io_local_app_dashboard::View::Glance {
                            shell.handle_input(ShellInput::CrownLongPressStart, &mut apps);
                            for _ in 0..24 {
                                shell.tick(0.05, &mut apps);
                            }
                            shell.handle_input(ShellInput::CrownLongPressEnd, &mut apps);
                            shell.tick(0.05, &mut apps);
                        }
                    }
                }
                // "up" and "down" are turns of their own: the crown had stopped before each.
                let rest = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| (0..10).for_each(|_| shell.tick(0.05, apps));
                if matches!(word, "up" | "down") {
                    rest(&mut shell, &mut apps);
                }
                for input in inputs {
                    shell.handle_input(*input, &mut apps);
                    shell.tick(0.05, &mut apps);
                    prompter_round(&mut scripts, &mut dashboards, provider.store.as_mut(), &mut apps);
                }
                // Along the page's menu to the row that says so, and a press.
                if matches!(word, "speed" | "end" | "find" | "travel") {
                    let wanted = match word {
                        "speed" => "Speed and bends",
                        "find" => "Find a place",
                        "travel" if io_local_app_dashboard::map::travel().starts_with('d') => "I am on foot",
                        "travel" => "I am in a car",
                        _ => "End the route",
                    };
                    shell.handle_input(Press, &mut apps);
                    let steps = apps.nav.menu_rows().iter().position(|row| *row == wanted).expect("a row");
                    for _ in 0..steps {
                        shell.handle_input(Turn(1), &mut apps);
                    }
                    shell.handle_input(Press, &mut apps);
                    rest(&mut shell, &mut apps);
                    rest(&mut shell, &mut apps);
                }
                if word == "map" {
                    apps.nav = io_local_app_nav::NavApp::new_standby();
                    shell.open_menu(&mut apps);
                    shell.tick(0.05, &mut apps);
                    assert!(apps.hub.focus(io_local_app_hub::MenuTarget::App(io_local_app_sdk::AppId::Nav)));
                    shell.handle_input(Press, &mut apps);
                    rest(&mut shell, &mut apps);
                    rest(&mut shell, &mut apps);
                }
                if word == "mark" {
                    // (now that the crown has been still for a while)
                    for _ in 0..4 {
                        rest(&mut shell, &mut apps);
                    }
                    shell.handle_input(ShellInput::TempleTap, &mut apps);
                    (0..5).for_each(|_| shell.tick(0.05, &mut apps));
                    shell.handle_input(ShellInput::TempleTapAgain, &mut apps);
                    (0..13).for_each(|_| shell.tick(0.05, &mut apps));
                    // How many the phone does not have yet, and what the glasses say.
                    let says = shell.toast().active_toast().map_or("", |toast| toast.preview.as_str());
                    writeln!(out, "M {} {}", shell.marks().len(), says).unwrap();
                }
                if word == "long" {
                    for _ in 0..24 {
                        shell.tick(0.05, &mut apps);
                    }
                    shell.handle_input(ShellInput::CrownLongPressEnd, &mut apps);
                    shell.tick(0.05, &mut apps);
                }
                if word == "more" {
                    for _ in 0..6 {
                        if apps.dashboard().view() != io_local_app_dashboard::View::Glance {
                            break;
                        }
                        rest(&mut shell, &mut apps);
                        shell.handle_input(Turn(1), &mut apps);
                        shell.tick(0.05, &mut apps);
                    }
                }
                if let Some(place) = apps.prompter.farewell() {
                    send_dashboards(&place.encode(), &mut link, &mut out);
                }
                send_outbound(&mut shell, &mut clock, uptime_ms, &mut link, &mut out);
            }
            "T" => {
                let mut left = rest.trim().parse::<u32>().unwrap_or(0);
                while left > 0 {
                    let step = left.min(50);
                    uptime_ms = uptime_ms.wrapping_add(step);
                    // As the firmware's sensors task does: a timer that has run out gets a banner.
                    io_local_app_dashboard::uptime(uptime_ms);
                    if let Some(banner) = io_local_app_dashboard::reply_overdue() {
                        shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(io_local_shell::own_card_toast(banner.title, banner.words.as_str(), banner.ms)));
                    }
                    while let Some(label) = io_local_app_dashboard::timer_rings() {
                        shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(io_local_protocol::notify::NotificationToast {
                            id: io_local_app_sdk::OWN_TOAST_ID,
                            app: io_local_protocol::notify::NotifyAppKind::Calendar,
                            ttl_ms: 10_000,
                            sender: "Timer done".try_into().unwrap(),
                            preview: label.as_str().try_into().unwrap(),
                            icon_16x16: None,
                        }));
                    }
                    let zone = clock.clock.zone;
                    if let Some(utc) = clock.clock.utc(uptime_ms as u64)
                        && clock.alarms.step(utc, uptime_ms as u64, shell.system().temple_open, &zone).is_some()
                    {
                        clock.say(uptime_ms, &mut link, &mut out);
                    }
                    clock.tell(uptime_ms, &mut shell);
                    shell.tick(step as f32 / 1000.0, &mut apps);
                    // The motion sensor's task: a reading every 5 ms, a head that lies still.
                    let [session, _, rate, _] = if shell.should_power_display() && shell.hosted_in_front() { apps.hosted.motion() } else { [0; 4] };
                    for at in (0..step).step_by(5) {
                        if stream.push([session, rate], &[0.0, 0.0, 1.0, 0.5, 0.0, -20.0], uptime_ms.wrapping_add(at)) {
                            let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
                            let len = stream.message([session, rate], &mut samples);
                            let n = rnlink::encode_data_frame(link.next_sequence(), Business::NativeAppData, false, &samples[..len], &mut frame).unwrap();
                            writeln!(out, "N {}", hex(&frame[..n])).unwrap();
                        }
                    }
                    for answer in prompter_round(&mut scripts, &mut dashboards, provider.store.as_mut(), &mut apps) {
                        send_dashboards(&answer.encode(), &mut link, &mut out);
                    }
                    mirror.step(uptime_ms.wrapping_add(100_000), &mut shell, &mut apps, &mut backend, &mut link, &mut out);
                    left -= step;
                }
                // As the sensors task does too: a to-do ticked off while the phone was away.
                if let Some(action) = io_local_app_dashboard::late_tick() {
                    send_action(&action, &mut link, &mut out);
                }
                todo_round(&mut dashboards, provider.store.as_mut(), &shell, uptime_ms, &mut link, &mut out);
                dashboards.settle(provider.store.as_mut(), uptime_ms, &mut shell, &mut apps, &mut link, &mut out);
                if let Some(place) = apps.prompter.farewell() {
                    send_dashboards(&place.encode(), &mut link, &mut out);
                }
                send_outbound(&mut shell, &mut clock, uptime_ms, &mut link, &mut out);
            }
            // A notification on the phone, as its own service tells of it: "new", "changed" or
            // "gone", its number, its category, and then the app, title, message, two buttons and second line.
            "A" => {
                use io_local_bt::ancs::{PhoneAlert, PhoneNotification};
                let mut words = rest.trim_start().splitn(4, ' ');
                let what = words.next().unwrap_or("");
                let uid = words.next().and_then(|word| word.parse().ok()).unwrap_or(0);
                let category = words.next().and_then(|word| word.parse().ok()).unwrap_or(0);
                let words_of_title = words.next().unwrap_or("");
                let mut parts = words_of_title.split('|').map(str::trim);
                let mut part = || parts.next().unwrap_or("");
                let one = PhoneNotification {
                    uid,
                    category,
                    app: part().try_into().unwrap_or_default(),
                    title: part().try_into().unwrap_or_default(),
                    message: part().try_into().unwrap_or_default(),
                    positive: part().try_into().unwrap_or_default(),
                    negative: part().try_into().unwrap_or_default(),
                };
                // As the service itself says who it is from: the name as written, and whether to a group.
                let mut raw = words_of_title.split('|').map(str::trim);
                let (app, title, group) = (raw.next().unwrap_or(""), raw.next().unwrap_or(""), raw.nth(3).is_some_and(|line| !line.is_empty()));
                let sender = PhoneNotification { uid, app: app.try_into().unwrap_or_default(), title: title.try_into().unwrap_or_default(), message: if group { "+" } else { "" }.try_into().unwrap(), ..Default::default() };
                SENDERS.with_borrow_mut(|all| {
                    all.retain(|one| one.uid != uid);
                    all.push(sender);
                });
                let said = match what {
                    "new" => PhoneAlert::New(one),
                    "changed" => PhoneAlert::Changed(one),
                    _ => PhoneAlert::Removed(uid),
                };
                io_local_app_dashboard::clock(shell.system().hour, shell.system().minute);
                if let Some(banner) = io_local_app_dashboard::phone_alert(&said) {
                    shell.system_mut().doing = io_local_app_dashboard::doing(shell.system());
                    shell.on_notify_message(banner);
                }
                let banner = shell.toast().active_toast().filter(|_| shell.toast().is_presenting());
                let text = banner.map_or(std::string::String::new(), |toast| format!("{} {}: {}", toast.ttl_ms, toast.sender, toast.preview));
                writeln!(out, "A {}", hex(text.as_bytes())).unwrap();
            }
            "C" => {
                shell.system_mut().ble_connected = rest.trim() == "1";
                mirror.connected = rest.trim() == "1";
                if rest.trim() != "1" {
                    io_local_app_dashboard::link_lost();
                    let turn = dashboards.desk.link_lost();
                    dashboards.act(turn, &mut shell, &mut apps, &mut link, &mut out);
                }
            }
            // About dashboards made in Lens: the glasses start again ("start"; "hung", the last run
            // ended while one was drawn), the crown is held as the temples open ("held"), frames
            // take too long ("slow") or no time ("drawn"), the chip may not be written yet ("early") or may
            // again ("late"), the next in the settings ("next"), what the phone has told is forgotten as by
            // a start ("todos"; the list comes back at the next `T`); and always, how things stand.
            "D" => {
                use io_local_app_dashboard::made;
                match rest.trim() {
                    "todos" => {
                        io_local_app_dashboard::reset();
                        io_local_app_dashboard::uptime(uptime_ms);
                    }
                    word @ ("start" | "hung") => {
                        for turn in dashboards.start(provider.store.as_mut(), word == "hung") {
                            dashboards.act(turn, &mut shell, &mut apps, &mut link, &mut out);
                        }
                        scripts = io_local_app_prompter::desk::Desk::new();
                        dashboards.with(provider.store.as_mut(), |_, shelf| scripts.start(shelf));
                    }
                    "held" => {
                        let turn = dashboards.desk.built_in_for_now();
                        dashboards.act(turn, &mut shell, &mut apps, &mut link, &mut out);
                    }
                    word @ ("slow" | "drawn") => {
                        for _ in 0..5 {
                            let turn = dashboards.desk.drew(if word == "slow" { 90 } else { 10 }, uptime_ms);
                            dashboards.act(turn, &mut shell, &mut apps, &mut link, &mut out);
                        }
                    }
                    "early" => dashboards.early = true,
                    "late" => dashboards.early = false,
                    "next" => shell.system_mut().dashboard = dashboards.desk.next(),
                    _ => {}
                }
                dashboards.settle(provider.store.as_mut(), uptime_ms, &mut shell, &mut apps, &mut link, &mut out);
                let text = format!(
                    "home={} name={} preview={} saved={},{} banner={}",
                    if made::chosen() { "made" } else { "built in" },
                    made::name(),
                    made::previewing() as u8,
                    dashboards.saved[0],
                    dashboards.saved[1],
                    shell.toast().active_toast().filter(|_| shell.toast().is_presenting()).map_or("", |toast| toast.preview.as_str()),
                );
                writeln!(out, "D {}", hex(text.as_bytes())).unwrap();
            }
            "S" => {
                let app = shell.active_app();
                if matches!(app, io_local_app_sdk::AppId::Hosted | io_local_app_sdk::AppId::Prompter) {
                    let words = if app == io_local_app_sdk::AppId::Hosted { hosted_words(&apps) } else { prompter_words(&apps) };
                    writeln!(out, "S {}", hex(words.as_bytes())).unwrap();
                    writeln!(out, ".").unwrap();
                    out.flush().unwrap();
                    continue;
                }
                let dashboard = apps.dashboard();
                let screen = dashboard.compose(shell.system(), &|text: &str| text.chars().count() as f32 * 8.0);
                let mut text = format!("{:?} {:?}", app, dashboard.view());
                if app == io_local_app_sdk::AppId::Hub {
                    let row: Vec<&str> = (0..apps.hub.count()).map(|index| apps.hub.item(index).label).collect();
                    text.push_str(&format!(" menu={} on={}", row.join(","), apps.hub.item(apps.hub.selected_index()).label));
                }
                // While a route is running the resting dashboard is the driving screen.
                let board = io_local_app_dashboard::board();
                if !board.nav().is_empty() {
                    // On foot the phone adds a seventh part, the bearing to walk, and the title says so.
                    let on_foot = board.nav().split('\u{1f}').nth(6).is_some_and(|bearing| !bearing.is_empty());
                    text.push_str(&format!(
                        " {} roads={} route={} pose={:?} | {}",
                        if on_foot { "Walking" } else { "Driving" },
                        board.roads().len(),
                        board.route().len(),
                        board.pose().map(|pose| (pose.at, pose.cos, pose.sin)),
                        board.nav().replace('\u{1f}', " | "),
                    ));
                }
                if app == io_local_app_sdk::AppId::Nav {
                    use io_local_app_dashboard::map;
                    text.push_str(&format!(
                        " map={} roads={} route={} pose={:?} words={:?} travel={} ahead={} near={:?}/{} marks={}",
                        map::mark(shell.system(), map::Look::Flat).map_or("coming", |mark| if mark == 0 { "none" } else { "there" }),
                        board.roads().len(),
                        board.route().len(),
                        board.pose().map(|pose| (pose.at, pose.cos, pose.sin)),
                        map::problem(shell.system()),
                        map::travel(),
                        board.nav_ahead().replace('\u{1f}', "/"),
                        board.voice(),
                        board.nav_near().replace('\u{1f}', "/"),
                        board.nav_marks(),
                    ));
                }
                if board.wants_notifications() {
                    text.push_str(&format!(
                        " notify={} teams={:?} other={:?}",
                        board.notify_count(),
                        board.notify_name("COM.MICROSOFT.SKYPE.TEAMS"),
                        board.notify_name("com.example.unlisted"),
                    ));
                }
                if !board.text(io_local_app_dashboard::FIELD_AGENDA).unwrap_or("").is_empty() {
                    let home = io_local_app_dashboard::home::home(board, shell.system());
                    text.push_str(&format!(
                        " home={}|{}|{}|{}|{}|{}|{}",
                        home.label,
                        home.title,
                        home.sub,
                        home.rain.map(|rain| rain.words).unwrap_or_default(),
                        home.sunset,
                        home.place,
                        home.rows.iter().map(|row| format!("{} ({})", row.text, row.when)).collect::<Vec<_>>().join("; "),
                    ));
                }
                let sys = shell.system();
                for (name, minute) in [("bell", sys.alarm_next), ("missed", sys.alarm_missed)] {
                    if let Some(minute) = minute {
                        text.push_str(&format!(" {name}={}:{:02}", minute / 60, minute % 60));
                    }
                }
                if shell.alarm_is_up() {
                    text.push_str(" alarm=ringing");
                }
                let (calendar, todos) = board.stale();
                if !calendar.is_empty() || !todos.is_empty() {
                    text.push_str(&format!(" stale={calendar}|{todos}"));
                }
                if let Some(place) = board.text(io_local_app_dashboard::FIELD_EVENT_PLACE).filter(|place| !place.is_empty()) {
                    text.push_str(&format!(" where={place}"));
                }
                // A timer counting down, and the banner of one that has run out.
                if !screen.timer.is_empty() {
                    text.push_str(&format!(" timer={}", screen.timer));
                }
                if let Some(toast) = shell.toast().active_toast().filter(|_| shell.toast().is_presenting()) {
                    text.push_str(&format!(" banner={}|{}", toast.sender, toast.preview.replace(" \n ", " / ")));
                }
                text.push_str(&format!("\n{}\n", screen.header));
                for line in &screen.lines {
                    text.push_str(&line.text);
                    text.push('\n');
                }
                text.push_str(&screen.footer);
                writeln!(out, "S {}", hex(text.as_bytes())).unwrap();
            }
            "M" => {
                if !rest.trim().is_empty() {
                    mirror.trouble = rest.trim().into();
                }
                mirror.draw(&mut shell, &mut apps, &mut backend);
                // Drawn here, so it is not drawn again: the mirror has to be told.
                mirror.mirror.drew();
                writeln!(out, "M {}", hex(&mirror.picture)).unwrap();
            }
            "V" => {
                if let Some(folder) = std::env::var_os("IO_LOCAL_SIM_SHOTS") {
                    use io_local_desktop_sim::png_out::{WAVEGUIDE_H, WAVEGUIDE_W, write_waveguide_png};
                    let backend = backend.get_or_insert_with(drawing);
                    io_local_desktop_sim::scenes::render_mono(&mut shell, &mut apps, backend);
                    let name: std::string::String = rest.trim().chars().filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
                    let path = std::path::Path::new(&folder).join(format!("{name}.png"));
                    write_waveguide_png(&path, backend.pixels(), WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
                }
            }
            "P" => {
                let mut info = [0u8; 20];
                info[..6].copy_from_slice(&mac);
                writeln!(out, "P {}", hex(&info)).unwrap();
            }
            "F" => {
                let value = rest.trim().parse().ok().and_then(io_local_app_dashboard::feed_value).unwrap_or("");
                writeln!(out, "F {}", hex(value.as_bytes())).unwrap();
            }
            "K" => provider.no_writing = rest.trim() == "1",
            "O" => {
                // Made again when next asked for, under another start's number.
                use io_local_hal::mic_stream::{CODEC_ADPCM, CODEC_OPUS};
                let codec = if rest.trim() == "1" { CODEC_OPUS } else { CODEC_ADPCM };
                SIM_AUDIO_CODEC.store(codec, std::sync::atomic::Ordering::Relaxed);
                provider.audio = None;
            }
            "B" => {
                link.reset_session();
                decoder.reset();
            }
            _ => writeln!(out, "E unknown command").unwrap(),
        }
        writeln!(out, ".").unwrap();
        out.flush().unwrap();
    }
}
