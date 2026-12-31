//! The display's level from the light around it, and the display's own heat. The rules and
//! their stock evidence are in `io_local_sensors::ambient` and `io_local_sensors::panel_heat`.
//!
//! - [`Light`] (sensors task): once the W1160 has given its ID, the level follows the light
//!   around the level the owner chose in Settings: lower in the dark (never under half of it),
//!   the chosen level in a room, higher only outdoors. A change made by hand holds for five
//!   seconds and then follows the light too, unless automatic brightness is off in Lens. With a
//!   map in front in the dark the least is a quarter.
//! - [`Heat`] (display task): each panel's temperature register is read once a minute while
//!   the display is on; at stock's warnings the display is dimmed, at stock's limit it is
//!   switched off for five minutes. Only with the panels' sensors switched on
//!   (`io_local_display::PANEL_TEMPERATURE_SENSOR`); without, nothing is read and the log says
//!   so once: there is then no heat watch.
//!
//! The factory record (NOR 0xFF2000, only ever read) gives the light sensor's coefficient and
//! the panels' temperature offsets. Without the offsets the registers are only logged.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use io_local_display::DisplayController;
use io_local_hal::log_println;
use io_local_sensors::panel_heat::{self as heat, HeatWatch, PanelHeat};
use io_local_sensors::{AutoLevel, Chosen, SensorHub, SensorTelemetry};
use io_local_storage::NorFlash;

/// The display follows the light. Off: the display stays at the chosen level, as it always has.
pub const AUTO_BRIGHTNESS: bool = true;
/// The panels' temperature is read while the display is on (stock reads it once a minute).
pub const PANEL_HEAT_WATCH: bool = true;
/// Stock does not read a panel's temperature until it has been on this long.
const PANEL_SETTLE_MS: u64 = 10_000;

/// The level the owner chose (Settings or the phone); bit 8: it holds whatever the light; bit 9: it
/// was set by hand just now, not come back to by waking. And when the display was put to it.
static CHOSEN: AtomicU32 = AtomicU32::new(200);
static CHOSEN_AT_MS: AtomicU32 = AtomicU32::new(0);
const FIXED: u32 = 1 << 8;
const HELD: u32 = 1 << 9;
/// A page with a map is in front.
static MAP: AtomicBool = AtomicBool::new(false);

fn put(word: u32) {
    CHOSEN_AT_MS.store(io_local_hal::time::now_ms() as u32, Relaxed);
    CHOSEN.store(word, Relaxed);
}

fn now_chosen() -> Chosen {
    let word = CHOSEN.load(Relaxed);
    Chosen { level: word as u8, fixed: word & FIXED != 0, at_ms: CHOSEN_AT_MS.load(Relaxed), held: word & HELD != 0 }
}

/// The display task says what level was chosen, and puts the display to it.
pub fn chosen(level: u8) {
    let fixed = level != io_local_app_sdk::BRIGHTNESS_AUTO && CHOSEN.load(Relaxed) & FIXED != 0;
    put(level as u32 | if fixed { FIXED } else { 0 } | if level != io_local_app_sdk::BRIGHTNESS_AUTO { HELD } else { 0 });
}

/// All the settings at once. False when the brightness among them is what it was: the display
/// then stays as it is, which may be dimmer than that.
pub fn chosen_with(level: u8, fixed: bool) -> bool {
    let was = now_chosen();
    if (was.level, was.fixed) == (level, fixed) {
        return false;
    }
    put(level as u32 | if fixed { FIXED } else { 0 } | if level != io_local_app_sdk::BRIGHTNESS_AUTO { HELD } else { 0 });
    true
}

/// The display is on again, at the chosen level.
pub fn woke() {
    put(CHOSEN.load(Relaxed) & !HELD);
}

/// A level that the light asked for is still wanted: none was chosen by hand meanwhile.
pub fn follows() -> bool {
    let chosen = now_chosen();
    let since = (io_local_hal::time::now_ms() as u32).wrapping_sub(chosen.at_ms);
    !chosen.fixed && !(chosen.held && since < io_local_sensors::ambient::HOLD_MS)
}

/// Whether a page with a map is in front.
pub fn map_in_front(shown: bool) {
    MAP.store(shown, Relaxed);
}

/// What the factory record holds for the display.
#[derive(Clone, Copy, Default)]
pub struct Factory {
    /// The record ends with its magic word.
    pub valid: bool,
    /// The panels' temperature offsets: left, right.
    pub temp_offsets: Option<(i16, i16)>,
    /// The light sensor's coefficient, in thousandths.
    pub light_milli: Option<u32>,
}

/// Read the three pieces of the factory record. Read only; a piece that cannot be read is absent.
pub fn read_factory() -> Factory {
    let nor = NorFlash::new();
    let at = heat::FACTORY_NOR_OFFSET;
    if nor.read_u32_uncached(at + heat::FACTORY_MAGIC_AT).ok() != Some(heat::FACTORY_MAGIC) {
        return Factory::default();
    }
    let mut offsets = [0u8; heat::FACTORY_TEMP_OFFSETS_LEN];
    let mut light = [0u8; heat::FACTORY_LIGHT_COEFFICIENT_LEN];
    Factory {
        valid: true,
        temp_offsets: nor
            .read_uncached(at + heat::FACTORY_TEMP_OFFSETS_AT, &mut offsets)
            .ok()
            .and_then(|()| heat::parse_temp_offsets(&offsets)),
        light_milli: nor
            .read_uncached(at + heat::FACTORY_LIGHT_COEFFICIENT_AT, &mut light)
            .ok()
            .and_then(|()| io_local_sensors::ambient::parse_coefficient_milli(&light)),
    }
}

/// The display's level from the light, for the sensors task.
pub struct Light {
    auto: AutoLevel,
    said_ms: u64,
}

impl Light {
    /// Say what the sensor is, and give it the factory's coefficient.
    pub fn start(hub: &mut SensorHub) -> Self {
        let factory = read_factory();
        if let Some(milli) = factory.light_milli {
            hub.ambient_mut().set_coefficient_milli(milli);
        }
        let ids = hub.ambient().ids();
        log_println!(
            "[LIGHT] sensor {} (bus {:?}; ID register read {:03X} on bus 1, {:03X} on bus 0; 0E6 is a W1160, 100 no answer) coefficient {}/1000 ({}) auto-brightness {}",
            if hub.ambient().is_present() { "found and started" } else { "not found, nothing written" },
            hub.ambient().bus(),
            ids[0],
            ids[1],
            hub.ambient().coefficient_milli(),
            if factory.light_milli.is_some() {
                "from the factory record"
            } else if factory.valid {
                "the factory record has none"
            } else {
                "no factory record"
            },
            if AUTO_BRIGHTNESS { "on" } else { "off" }
        );
        Self { auto: AutoLevel::new(), said_ms: 0 }
    }

    /// One reading. `Some(level)` when the display is to move to a new level.
    pub fn step(&mut self, hub: &SensorHub, t: &SensorTelemetry, screen_on: bool, dark: bool, now_ms: u64) -> Option<u8> {
        if !AUTO_BRIGHTNESS || !t.ambient_present || !screen_on {
            return None;
        }
        let chosen = now_chosen();
        let moved = self.auto.step(t.ambient_lux, chosen, dark && MAP.load(Relaxed), now_ms as u32);
        if now_ms.saturating_sub(self.said_ms) >= 60_000 {
            self.said_ms = now_ms;
            let (ch0, ch1) = hub.ambient().last_raw();
            log_println!(
                "[LIGHT] {} lux (channels {} {}) chosen level {} (held {}) -> {:?}",
                t.ambient_lux,
                ch0,
                ch1,
                chosen.level,
                chosen.fixed,
                moved
            );
        }
        moved
    }
}

/// The panels' last temperature reading and when it was taken, for the once-a-minute power
/// line: the display task's own line about it is gone from the log within a minute, and
/// nothing is read while the display is off. `LAST_PANELS`: bit 31 there is a reading, bits
/// 30 and 29 the left and the right have degrees, then the two registers. `LAST_PANELS_C`:
/// the degrees, the left in the high half.
static LAST_PANELS: AtomicU32 = AtomicU32::new(0);
static LAST_PANELS_C: AtomicU32 = AtomicU32::new(0);
static LAST_PANELS_MS: AtomicU32 = AtomicU32::new(0);

fn note_panels(left: u8, right: u8, degrees: (Option<i16>, Option<i16>)) {
    LAST_PANELS_C.store((degrees.0.unwrap_or(0) as u16 as u32) << 16 | degrees.1.unwrap_or(0) as u16 as u32, Relaxed);
    LAST_PANELS_MS.store(io_local_hal::time::now_ms() as u32, Relaxed);
    LAST_PANELS.store(
        (1 << 31) | (degrees.0.is_some() as u32) << 30 | (degrees.1.is_some() as u32) << 29 | (left as u32) << 8 | right as u32,
        Relaxed,
    );
}

/// The panels' last temperature reading and how old it is, as text.
pub struct PanelsSaid;

impl core::fmt::Display for PanelsSaid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let word = LAST_PANELS.load(Relaxed);
        if word & (1 << 31) == 0 {
            return f.write_str("never read (the panels have not been on since the start)");
        }
        let age = (io_local_hal::time::now_ms() as u32).wrapping_sub(LAST_PANELS_MS.load(Relaxed)) / 1000;
        let (left, right) = ((word >> 8) as u8, word as u8);
        let c = LAST_PANELS_C.load(Relaxed);
        let degrees = |has: u32, value: u32| (word & has != 0).then_some(value as u16 as i16);
        match (degrees(1 << 30, c >> 16), degrees(1 << 29, c)) {
            (None, None) => write!(f, "registers {:02X} {:02X} (no degrees), {} s ago", left, right, age),
            (l, r) => write!(f, "L {:?} C R {:?} C (registers {:02X} {:02X}), {} s ago", l, r, left, right, age),
        }
    }
}

/// The panels' heat, for the display task.
pub struct Heat {
    offsets: Option<(i16, i16)>,
    watch: HeatWatch,
    next_look_ms: u64,
    on_since_ms: Option<u64>,
    off_until_ms: Option<u64>,
}

impl Heat {
    pub fn start() -> Self {
        let factory = read_factory();
        match factory.temp_offsets {
            Some((left, right)) => log_println!("[DISP] panel temperature offsets from the factory record: L {} R {}", left, right),
            None => log_println!(
                "[DISP] no panel temperature offsets ({}): the registers will only be logged",
                if factory.valid { "the factory record has none" } else { "no factory record" }
            ),
        }
        if PANEL_HEAT_WATCH && !io_local_display::PANEL_TEMPERATURE_SENSOR {
            log_println!(
                "[DISP] panel temperature: NO READING and no heat watch. The panels' sensors are not switched on (stock writes panel registers 0x14=0xB2 and 0x3A=0x01 at power-on, then reads 0x5A; io-local does not make those writes)"
            );
        }
        Self { offsets: factory.temp_offsets, watch: HeatWatch::new(), next_look_ms: 0, on_since_ms: None, off_until_ms: None }
    }

    /// Whether the panels are being kept off to cool.
    pub fn held_off(&mut self, now_ms: u64) -> bool {
        match self.off_until_ms {
            Some(until) if now_ms >= until => {
                self.off_until_ms = None;
                self.watch.resume();
                log_println!("[DISP] panels have had their five minutes off; the display may come back, dimmed");
                false
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Between frames: look at the panels' temperature if it is time to.
    pub fn step(&mut self, display: &mut DisplayController, now_ms: u64) {
        if !PANEL_HEAT_WATCH {
            return;
        }
        if !display.is_powered() {
            self.on_since_ms = None;
            return;
        }
        let on_since = *self.on_since_ms.get_or_insert(now_ms);
        if now_ms < self.next_look_ms || now_ms.saturating_sub(on_since) < PANEL_SETTLE_MS {
            return;
        }
        let Some((left, right)) = display.read_temperature_regs() else { return };
        let chosen = now_chosen().level;
        let degrees = self.offsets.map(|(off_l, off_r)| (heat::panel_temp_c(left, off_l), heat::panel_temp_c(right, off_r)));
        note_panels(left, right, degrees.unwrap_or((None, None)));
        let Some((off_l, off_r)) = self.offsets else {
            self.next_look_ms = now_ms + heat::LOOK_MS;
            log_println!("[DISP] panel temperature registers L={:02X} R={:02X} (no offsets, so no degrees)", left, right);
            return;
        };
        let (left_c, right_c) = (heat::panel_temp_c(left, off_l), heat::panel_temp_c(right, off_r));
        if left_c.is_none() && right_c.is_none() {
            // 00 or FF from both: the panels said nothing. Not "cool".
            self.next_look_ms = now_ms + heat::LOOK_MS;
            log_println!("[DISP] panels gave NO temperature reading (registers {:02X} {:02X}): no heat watch this minute", left, right);
            return;
        }
        let before = self.watch.heat();
        let now = self.watch.step(left_c, right_c);
        self.next_look_ms = now_ms + if now > PanelHeat::Cool { heat::LOOK_WARM_MS } else { heat::LOOK_MS };
        display.set_brightness_cap(now.cap(chosen));
        log_println!(
            "[DISP] panels L={:?} C R={:?} C (registers {:02X} {:02X}) {:?}{}",
            left_c,
            right_c,
            left,
            right,
            now,
            if now > PanelHeat::Cool { " - dimmed" } else { "" }
        );
        if now == PanelHeat::Off && before != PanelHeat::Off {
            self.off_until_ms = Some(now_ms + heat::OFF_HOLD_MS);
            log_println!("[DISP] panels at stock's limit of {} C: display off for five minutes", heat::OFF_C);
        }
    }
}
