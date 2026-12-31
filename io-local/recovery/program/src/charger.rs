//! Keeps the batteries charging, as io-local's `charge_feed.rs` and `battery_care.rs` do it: without a
//! feed about every half second the chargers stop.

use super::*;
use core::cell::RefCell;
use core::sync::atomic::AtomicU8;
use io_local_hal::i2c::{BesI2c, I2cBus};
use io_local_hal::{gpio, time};
use io_local_pac::i2c_addr::{GAUGE_LEFT_MAX17335, GAUGE_RIGHT_MAX17335};
use io_local_sensors::safety::{FeedClock, FeedWatch};
use io_local_sensors::{feed_charge_watchdog, power, read_fuel_gauge};

const POWER_PIN: u8 = 0x54;
const ADDRS: [u8; 2] = [GAUGE_LEFT_MAX17335, GAUGE_RIGHT_MAX17335];
/// For a job that must not run out of power.
#[cfg(any(feature = "restore", feature = "replace"))]
const ENOUGH: u8 = 50;

struct Care {
    clock: FeedClock,
    watch: [FeedWatch; 2],
    held: [bool; 2],
    looked_ms: u32,
}

static CARE: embassy_sync::blocking_mutex::Mutex<CriticalSectionRawMutex, RefCell<Care>> = embassy_sync::blocking_mutex::Mutex::new(RefCell::new(Care {
    clock: FeedClock::new(),
    watch: [FeedWatch::new(), FeedWatch::new()],
    held: [false; 2],
    looked_ms: 0,
}));
/// Percent of the emptier battery, 0 if one does not answer.
pub static LEVEL: AtomicU8 = AtomicU8::new(0);

fn look(care: &mut Care) {
    let i2c = BesI2c::new(I2cBus::Bus0);
    let mut lowest = 100;
    for side in 0..2 {
        if let Ok(battery) = read_fuel_gauge(&i2c, ADDRS[side]) {
            care.held[side] = care.watch[side].step(&battery).is_some();
            lowest = lowest.min(battery.soc_pct);
        } else {
            lowest = 0;
        }
    }
    LEVEL.store(lowest, Relaxed);
}

fn powered() -> bool {
    !gpio::read_pin(POWER_PIN)
}

/// On the charger and at least half full.
#[cfg(any(feature = "restore", feature = "replace"))]
pub fn fit() -> bool {
    powered() && LEVEL.load(Relaxed) >= ENOUGH
}

/// Feeds if it is time. Returns the milliseconds until the next.
pub fn poke() -> u32 {
    CARE.lock(|care| {
        let mut care = care.borrow_mut();
        let (power, now) = (powered(), time::now_ms() as u32);
        if now.wrapping_sub(care.looked_ms) > 10_000 {
            care.looked_ms = now;
            look(&mut care);
        }
        if care.clock.due(power, now) {
            let i2c = BesI2c::new(I2cBus::Bus0);
            for side in 0..2 {
                if !care.held[side] {
                    let _ = feed_charge_watchdog(&i2c, ADDRS[side]);
                }
            }
        }
        if power { care.clock.wait_ms(now) } else { 500 }
    })
}

pub fn first() {
    CARE.lock(|care| look(&mut care.borrow_mut()));
    poke();
    let _ = power::input_hold_reset(power::DEFAULT_HOLD_RESET_SECONDS);
    let _ = power::boost_floor_as_stock(&BesI2c::new(I2cBus::Bus2));
}

#[embassy_executor::task]
pub async fn task() {
    loop {
        Timer::after(Duration::from_millis(poke().max(20) as u64)).await;
    }
}
