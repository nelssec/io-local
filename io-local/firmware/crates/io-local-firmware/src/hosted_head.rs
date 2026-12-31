//! What a hosted app that asked is told of the way the head moves. All of it comes from readings
//! the motion sensor's task makes anyway while the display is on: the sensor is never set, woken
//! or read for this. Nothing runs while `HOSTED_MOTION_ATOMIC` is 0, as it is without such an app.

use core::cell::RefCell;
use core::sync::atomic::Ordering;

use critical_section::Mutex;
use io_local_imu::glance::Glance;
use io_local_protocol::hosted::GLANCES_UP;
use io_local_protocol::hosted_motion::MotionStream;

use crate::events::{BLE_OUTBOUND_CH, BleOutbound, HOSTED_MOTION_ATOMIC, OsEvent, post_ble_outbound, post_os_event};

static STREAM: Mutex<RefCell<(MotionStream, Glance)>> = Mutex::new(RefCell::new((MotionStream::new(), Glance::new())));

/// After each reading with the display on.
#[inline(never)]
pub fn read(now_ms: u32, pitch_deg: f32, roll_deg: f32, [ax, ay, az]: [f32; 3], [gx, gy, gz]: [f32; 3]) {
    let wanted = HOSTED_MOTION_ATOMIC.load(Ordering::Relaxed);
    if wanted == 0 {
        return;
    }
    let [session, events, rate, _] = wanted.to_le_bytes();
    let (whole, up) = critical_section::with(|cs| {
        let (stream, glance) = &mut *STREAM.borrow_ref_mut(cs);
        (
            stream.push([session, rate], &[ax, ay, az, gx, gy, gz], now_ms),
            events & GLANCES_UP != 0 && glance.up(pitch_deg, roll_deg, gx, gz),
        )
    });
    // Anything else that waits to be sent goes first, and this one is then left out.
    if whole && BLE_OUTBOUND_CH.is_empty() {
        post_ble_outbound(BleOutbound::HostedSamples);
    }
    if up {
        post_os_event(OsEvent::GlanceUp);
    }
}

/// The newest message, or 0 if the app it was for has left the front since.
#[inline(never)]
pub fn message(to: &mut [u8]) -> usize {
    let [session, _, rate, _] = HOSTED_MOTION_ATOMIC.load(Ordering::Relaxed).to_le_bytes();
    critical_section::with(|cs| STREAM.borrow_ref(cs).0.message([session, rate], to))
}
