//! `W1160` ambient light sensor, driven as the stock firmware drives it, and the rule that
//! turns light into a display level.
//!
//! Read out of Strix OS 1.0.8.22 (`nuttx_ap.bin`, `w1160_driver_uorb_init` at file offset
//! 0x6b32cc and what it calls):
//! - seven-bit address `0x48` (0x6b331c), looked for on the second bus and then the first;
//! - the chip is the right one only if register `0x3E` reads `0xE6` (`w1160_checkid`, 0x6b3150);
//! - reset `0x80 = 1`, 5 ms, then the settings in [`START_WRITES`], the last of which
//!   (`0x00 = 2`) starts measuring (0x6b3afa..0x6b3bf6);
//! - a reading is there when bit 7 of `0x10` is set; five bytes at `0x13` hold two channels,
//!   each a 12-bit count with a 4-bit range (0x6b367c);
//! - lux = channel 0 scaled by its range, times 0.0113 (0.00855 when channel 1 is at least 2.5
//!   times channel 0), times a factory coefficient kept as text in the factory record.
//!
//! Nothing is written to a chip that does not give the right ID.

use io_local_hal::i2c::{BesI2c, I2cBus};
use io_local_hal::time;
use io_local_pac::i2c_addr;

/// Illuminance reported while no sensor answers (ordinary room light).
pub const DEFAULT_FALLBACK_LUX: u16 = 250;

const REG_ID: u8 = 0x3E;
const ID_W1160: u8 = 0xE6;
const REG_RESET: u8 = 0x80;
const REG_FLAGS: u8 = 0x10;
const FLAG_READY: u8 = 0x80;
const REG_DATA: u8 = 0x13;

/// Stock's settings, in stock's order. The last starts the measuring.
pub const START_WRITES: [(u8, u8); 13] = [
    (0x6D, 0x0A),
    (0x6E, 0x00),
    (0x6F, 0x0F),
    (0x07, 0x00),
    (0x08, 0x00),
    (0x6A, 0xC0),
    (0x6C, 0x08),
    (0xA4, 0x07),
    (0x17, 0xAA),
    (0x6B, 0x00),
    (0xA1, 0x03),
    (0x3D, 0x00),
    (0x00, 0x02),
];

/// How far a count is shifted for each of the sixteen ranges (stock's table at 0x2908b0).
const RANGE_SHIFT: [u8; 16] = [20, 18, 16, 15, 14, 13, 12, 11, 10, 8, 6, 4, 3, 2, 1, 0];

/// The factory coefficient when the factory record has none: stock's own default, 1.
pub const COEFFICIENT_ONE: u32 = 1000;

/// One channel out of two bytes of the reading: 4 bits of range, 12 of count.
pub const fn channel(hi: u8, lo: u8) -> u32 {
    let count = (((hi as u32) << 8) | lo as u32) & 0x0FFF;
    count << RANGE_SHIFT[(hi >> 4) as usize]
}

/// Lux from the two channels and the factory coefficient in thousandths, as stock reckons it.
pub fn lux_from_channels(ch0: u32, ch1: u32, coefficient_milli: u32) -> u32 {
    // Stock: ch1 / ch0 >= 2.5 picks the smaller factor.
    let per_million: u64 = if ch0 != 0 && (ch1 as u64) * 2 >= (ch0 as u64) * 5 { 8_550 } else { 11_300 };
    let lux = ch0 as u64 * per_million / 1_000_000 * coefficient_milli as u64 / 1000;
    lux.min(u32::MAX as u64) as u32
}

/// The coefficient out of the factory record's text ("1.2345"), in thousandths. Stock takes it
/// only if it is a plain number above nought; anything else is 1.
pub fn parse_coefficient_milli(text: &[u8]) -> Option<u32> {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    let text = &text[..end];
    let (mut whole, mut frac, mut scale, mut seen_dot, mut digits) = (0u32, 0u32, 1u32, false, 0u32);
    for &b in text {
        match b {
            b'0'..=b'9' => {
                digits += 1;
                let d = (b - b'0') as u32;
                if !seen_dot {
                    whole = whole.checked_mul(10)?.checked_add(d)?;
                } else if scale < 1000 {
                    frac = frac * 10 + d;
                    scale *= 10;
                }
            }
            b'.' if !seen_dot => seen_dot = true,
            _ => return None,
        }
    }
    if digits == 0 || whole > 1000 {
        return None;
    }
    let milli = whole * 1000 + frac * (1000 / scale);
    (milli > 0).then_some(milli)
}

/// Driver for the `W1160`, quiet when the chip is absent.
#[derive(Debug, Clone, Copy)]
pub struct AmbientLightSensor {
    bus: Option<I2cBus>,
    addr: u8,
    fallback_lux: u16,
    last_lux: u16,
    last_raw: (u32, u32),
    coefficient_milli: u32,
    /// What register 0x3E read on each bus tried, for the log (0x100 = no answer).
    ids: [u16; 2],
}

impl AmbientLightSensor {
    /// Look for the chip on `first` (the second bus, as stock) and then `second` (the first bus).
    /// A bus where `0x3E` does not read `0xE6` is not written to at all.
    pub fn probe(first: &BesI2c, second: Option<&BesI2c>) -> Self {
        let addr = i2c_addr::LIGHT_SENSOR_W1160;
        let mut ids = [0x100u16; 2];
        let mut bus = None;
        if Self::try_init_on(first, addr, &mut ids[0]) {
            bus = Some(I2cBus::Bus1);
        } else if let Some(second) = second
            && Self::try_init_on(second, addr, &mut ids[1])
        {
            bus = Some(I2cBus::Bus0);
        }
        Self {
            bus,
            addr,
            fallback_lux: DEFAULT_FALLBACK_LUX,
            last_lux: DEFAULT_FALLBACK_LUX,
            last_raw: (0, 0),
            coefficient_milli: COEFFICIENT_ONE,
            ids,
        }
    }

    fn try_init_on(i2c: &BesI2c, addr: u8, id: &mut u16) -> bool {
        match i2c.read_reg(addr, REG_ID) {
            Ok(value) => *id = value as u16,
            Err(_) => return false,
        }
        if *id != ID_W1160 as u16 {
            return false;
        }
        if i2c.write_reg(addr, REG_RESET, 1).is_err() {
            return false;
        }
        time::delay_ms(5);
        if i2c.read_reg(addr, REG_ID) != Ok(ID_W1160) {
            return false;
        }
        START_WRITES.iter().all(|&(reg, value)| i2c.write_reg(addr, reg, value).is_ok())
    }

    /// Returns `true` if a `W1160` gave its ID and took its settings.
    #[inline]
    pub const fn is_present(&self) -> bool {
        self.bus.is_some()
    }

    /// The bus the sensor answered on, if it did.
    #[inline]
    pub const fn bus(&self) -> Option<I2cBus> {
        self.bus
    }

    /// What register 0x3E read on the second and on the first bus (0x100 = no answer).
    #[inline]
    pub const fn ids(&self) -> [u16; 2] {
        self.ids
    }

    /// The last two channels read, scaled by their ranges.
    #[inline]
    pub const fn last_raw(&self) -> (u32, u32) {
        self.last_raw
    }

    /// Set the factory coefficient, in thousandths.
    #[inline]
    pub fn set_coefficient_milli(&mut self, milli: u32) {
        self.coefficient_milli = milli.max(1);
    }

    #[inline]
    pub const fn coefficient_milli(&self) -> u32 {
        self.coefficient_milli
    }

    /// Override the lux reported when no sensor is there.
    #[inline]
    pub fn set_fallback_lux(&mut self, lux: u16) {
        self.fallback_lux = lux;
        if self.bus.is_none() {
            self.last_lux = lux;
        }
    }

    /// Last measured (or fallback) illuminance in lux.
    #[inline]
    pub const fn last_lux(&self) -> u16 {
        self.last_lux
    }

    /// Read the illuminance in lux; the last value if no new reading is ready or the chip does
    /// not answer, the fallback if there is no chip. `on_bus1` and `on_bus0` are the second and
    /// the first bus.
    pub fn read_lux(&mut self, on_bus1: &BesI2c, on_bus0: Option<&BesI2c>) -> u16 {
        let i2c = match self.bus {
            Some(I2cBus::Bus1) => on_bus1,
            Some(I2cBus::Bus0) => match on_bus0 {
                Some(b) => b,
                None => return self.last_lux,
            },
            _ => {
                self.last_lux = self.fallback_lux;
                return self.fallback_lux;
            }
        };
        if !i2c.read_reg(self.addr, REG_FLAGS).is_ok_and(|flags| flags & FLAG_READY != 0) {
            return self.last_lux;
        }
        let mut data = [0u8; 5];
        if i2c.write_read(self.addr, &[REG_DATA], &mut data).is_err() {
            return self.last_lux;
        }
        let (ch0, ch1) = (channel(data[0], data[1]), channel(data[2], data[3]));
        self.last_raw = (ch0, ch1);
        self.last_lux = lux_from_channels(ch0, ch1, self.coefficient_milli).min(u16::MAX as u32) as u16;
        self.last_lux
    }
}

/// Under this the display may go down to its floor.
pub const DIM_LUX: u16 = 10;
/// From here up to [`OUTDOOR_LUX`] the display is at the level the owner chose.
pub const ROOM_LUX: u16 = 150;
/// Above this the display may go above the owner's level.
pub const OUTDOOR_LUX: u16 = 3_000;
/// From here the display is at its brightest.
pub const SUN_LUX: u16 = 20_000;
/// The display never goes under this by itself.
pub const AUTO_FLOOR: u8 = 40;

/// The display level for `lux`, around the level the owner chose (`chosen`, the Settings value).
///
/// - indoors it never goes above `chosen`, and never under half of it (nor under
///   [`AUTO_FLOOR`], unless `chosen` itself is lower): a sensor reading nought in a lit room
///   leaves the display readable;
/// - only above [`OUTDOOR_LUX`] does it rise above `chosen`, to full at [`SUN_LUX`].
pub fn auto_brightness(lux: u16, chosen: u8) -> u8 {
    level_above(lux, chosen, chosen / 2)
}

/// The same for a map in the dark, which is on for a whole drive: down to a quarter of `chosen`,
/// and still not under [`AUTO_FLOOR`].
pub fn map_brightness(lux: u16, chosen: u8) -> u8 {
    level_above(lux, chosen, chosen / 4)
}

fn level_above(lux: u16, chosen: u8, least: u8) -> u8 {
    let chosen32 = chosen as u32;
    let floor = least.max(AUTO_FLOOR).min(chosen) as u32;
    let lux32 = lux as u32;
    let level = if lux <= DIM_LUX {
        floor
    } else if lux < ROOM_LUX {
        floor + (chosen32 - floor) * (lux32 - DIM_LUX as u32) / (ROOM_LUX - DIM_LUX) as u32
    } else if lux <= OUTDOOR_LUX {
        chosen32
    } else if lux < SUN_LUX {
        chosen32 + (255 - chosen32) * (lux32 - OUTDOOR_LUX as u32) / (SUN_LUX - OUTDOOR_LUX) as u32
    } else {
        255
    };
    level as u8
}

/// How long a level set by hand holds before it follows the light.
pub const HOLD_MS: u32 = 5_000;

/// What the display was last put to by hand, or by waking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chosen {
    pub level: u8,
    /// It holds until another is chosen: automatic brightness is off.
    pub fixed: bool,
    /// When the display was put to it, in milliseconds: another time, and it was put there again.
    pub at_ms: u32,
    /// It was set by hand, and is held a while. Not so on waking, or for "Auto".
    pub held: bool,
}

/// Follows the light from one reading to the next, a second apart.
#[derive(Clone, Copy, Debug)]
pub struct AutoLevel {
    smoothed: f32,
    last: u8,
    from: Option<Chosen>,
}

impl AutoLevel {
    pub const fn new() -> Self {
        Self { smoothed: 0.0, last: 0, from: None }
    }

    /// One reading with the display on. `Some(level)` when it is to move there. `map`: a map is in
    /// front, and it is dark.
    pub fn step(&mut self, lux: u16, chosen: Chosen, map: bool, now_ms: u32) -> Option<u8> {
        if self.from != Some(chosen) {
            // The display is at the chosen level now, and moves from there.
            *self = Self { smoothed: chosen.level as f32, last: chosen.level, from: Some(chosen) };
        }
        if chosen.fixed || chosen.held && now_ms.wrapping_sub(chosen.at_ms) < HOLD_MS {
            return None;
        }
        let target = if map { map_brightness(lux, chosen.level) } else { auto_brightness(lux, chosen.level) };
        // A quarter of the way each reading: a few seconds from one level to another.
        self.smoothed += 0.25 * (target as f32 - self.smoothed);
        let level = (self.smoothed + 0.5).clamp(0.0, 255.0) as u8;
        if level.abs_diff(self.last) >= 5 || (level == target && level != self.last) {
            self.last = level;
            return Some(level);
        }
        None
    }
}

impl Default for AutoLevel {
    fn default() -> Self {
        Self::new()
    }
}

/// The older fixed curve, kept for callers that have no chosen level: `24..=255`.
pub const fn recommended_panel_brightness(lux: u16) -> u8 {
    let x = lux as u32;
    let y = if x <= 10 {
        24 + (x * 16) / 10
    } else if x <= 100 {
        40 + ((x - 10) * 50) / 90
    } else if x <= 500 {
        90 + ((x - 100) * 60) / 400
    } else if x <= 2_000 {
        150 + ((x - 500) * 45) / 1_500
    } else if x <= 10_000 {
        195 + ((x - 2_000) * 40) / 8_000
    } else if x <= 30_000 {
        235 + ((x - 10_000) * 20) / 20_000
    } else {
        255
    };
    y as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_channel_is_twelve_bits_shifted_by_its_range() {
        assert_eq!(channel(0xF1, 0x23), 0x123);
        assert_eq!(channel(0x0F, 0xFF), 0xFFF << 20);
        assert_eq!(channel(0x91, 0x00), 0x100 << 8);
    }

    #[test]
    fn lux_is_reckoned_as_stock_reckons_it() {
        // 0.0113 lux a count; the factory coefficient multiplies it.
        assert_eq!(lux_from_channels(100_000, 0, 1000), 1130);
        assert_eq!(lux_from_channels(100_000, 0, 2500), 2825);
        // Channel 1 at 2.5 times channel 0 or more: 0.00855.
        assert_eq!(lux_from_channels(100_000, 249_999, 1000), 1130);
        assert_eq!(lux_from_channels(100_000, 250_000, 1000), 855);
        assert_eq!(lux_from_channels(0, 5_000, 1000), 0);
        // The largest reading there can be does not overflow.
        assert!(lux_from_channels(0xFFF << 20, 0, 1_000_000) > 1_000_000);
    }

    #[test]
    fn the_factory_coefficient_is_read_from_its_text() {
        assert_eq!(parse_coefficient_milli(b"1.25\0\0\0"), Some(1250));
        assert_eq!(parse_coefficient_milli(b"3"), Some(3000));
        assert_eq!(parse_coefficient_milli(b"0.87654321"), Some(876));
        assert_eq!(parse_coefficient_milli(b"12.5"), Some(12_500));
        assert_eq!(parse_coefficient_milli(b""), None);
        assert_eq!(parse_coefficient_milli(b"\0\0"), None);
        assert_eq!(parse_coefficient_milli(b"0"), None);
        assert_eq!(parse_coefficient_milli(b"-1.5"), None);
        assert_eq!(parse_coefficient_milli(b"1.2e3"), None);
        assert_eq!(parse_coefficient_milli(b"\xFF\xFF\xFF"), None);
        assert_eq!(parse_coefficient_milli(b"99999999999"), None);
    }

    #[test]
    fn indoors_the_display_never_goes_above_the_chosen_level_nor_under_its_floor() {
        for chosen in [0u8, 15, 39, 40, 41, 100, 179, 200, 255] {
            let floor = (chosen / 2).max(AUTO_FLOOR).min(chosen);
            let mut last = 0u8;
            for lux in 0..=u16::MAX {
                let level = auto_brightness(lux, chosen);
                assert!(level >= floor, "chosen {chosen} lux {lux}");
                if lux <= OUTDOOR_LUX {
                    assert!(level <= chosen, "chosen {chosen} lux {lux}");
                }
                // More light never dims it.
                assert!(level >= last, "chosen {chosen} lux {lux}");
                last = level;
            }
        }
    }

    /// The display's level after `seconds` with a reading each, from `level` on.
    fn after(auto: &mut AutoLevel, mut level: u8, lux: u16, chosen: Chosen, map: bool, seconds: core::ops::Range<u32>) -> u8 {
        for second in seconds {
            level = auto.step(lux, chosen, map, second * 1_000).unwrap_or(level);
        }
        level
    }

    #[test]
    fn a_level_set_by_hand_holds_five_seconds_and_then_follows_the_light_with_the_display_still_on() {
        let mut auto = AutoLevel::new();
        let woke = Chosen { level: 200, fixed: false, at_ms: 0, held: false };
        assert_eq!(after(&mut auto, 200, 5, woke, false, 1..40), 100);
        // Turned down at dusk, on a drive: just what was set, and then around it.
        let set = Chosen { level: 120, fixed: false, at_ms: 40_000, held: true };
        assert_eq!(after(&mut auto, 120, 5, set, false, 40..45), 120);
        assert!(after(&mut auto, 120, 5, set, false, 45..47) < 120);
        assert_eq!(after(&mut auto, 0, 5, set, false, 47..80), 60);
        assert_eq!(after(&mut auto, 60, 500, set, false, 80..120), 120, "and up again by day");
        // With automatic brightness off it holds, in the dark and in the sun.
        let fixed = Chosen { fixed: true, at_ms: 120_000, ..set };
        assert_eq!(after(&mut auto, 120, 0, fixed, true, 120..400), 120);
        assert_eq!(after(&mut auto, 120, u16::MAX, fixed, false, 400..500), 120);
        // The clock coming round again is no matter.
        let late = Chosen { at_ms: u32::MAX - 1_000, ..set };
        assert_eq!(auto.step(5, late, false, 3_000), None);
        assert!(auto.step(5, late, false, 5_000).is_some());
    }

    #[test]
    fn a_display_put_back_to_the_chosen_level_is_dimmed_again() {
        // Off and on again within a reading, or a setting sent once more: it is bright again, and
        // the light the same as ever.
        let mut auto = AutoLevel::new();
        let woke = Chosen { level: 200, fixed: false, at_ms: 0, held: false };
        assert_eq!(after(&mut auto, 200, 0, woke, false, 1..40), 100);
        assert_eq!(after(&mut auto, 200, 0, Chosen { at_ms: 41_500, ..woke }, false, 42..80), 100);
    }

    #[test]
    fn a_map_in_the_dark_goes_down_to_a_quarter_and_not_under_the_floor() {
        let mut auto = AutoLevel::new();
        let woke = Chosen { level: 200, fixed: false, at_ms: 0, held: false };
        assert_eq!(after(&mut auto, 200, 5, woke, true, 1..40), 50);
        assert_eq!(after(&mut auto, 50, 5, woke, false, 40..80), 100, "another page in front");
        for chosen in 0..=255u8 {
            assert_eq!(map_brightness(0, chosen), (chosen / 4).max(AUTO_FLOOR).min(chosen));
            assert_eq!(map_brightness(ROOM_LUX, chosen), chosen);
            assert!((0..200).all(|lux| map_brightness(lux, chosen) <= auto_brightness(lux, chosen)));
        }
    }

    #[test]
    fn the_levels_at_the_named_lights() {
        assert_eq!(auto_brightness(0, 200), 100);
        assert_eq!(auto_brightness(DIM_LUX, 200), 100);
        assert_eq!(auto_brightness(ROOM_LUX, 200), 200);
        assert_eq!(auto_brightness(1_000, 200), 200);
        assert_eq!(auto_brightness(OUTDOOR_LUX, 200), 200);
        assert_eq!(auto_brightness(SUN_LUX, 200), 255);
        assert_eq!(auto_brightness(u16::MAX, 200), 255);
        // A low chosen level is not raised by the floor.
        assert_eq!(auto_brightness(0, 30), 30);
        assert_eq!(auto_brightness(0, 60), 40);
    }
}
