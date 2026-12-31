#![no_std]
//! 6-axis IMU drivers (TDK ICM45608 & ST LSM6DSR/LSM6DSO), mount-angle calibration,
//! 3DoF spring-damped spatial HUD anti-shake stabilizer, legacy head-up wake detection,
//! and the unified io-local head & temple-tap gesture engine (`gestures`).

pub mod calibration;
pub mod driver;
pub mod gestures;
pub mod glance;
pub mod heading;
pub mod headup;
pub mod mag;
pub mod mag_cal;
pub mod mag_setup;
pub mod mag_probe;
pub mod stabilizer;
pub mod stillness;

/// `f32::clamp`, with its refusal of a reversed or NaN range kept, but without the two numbers
/// in the panic's words: printing them was the only use of float `{:?}` in the image, and it
/// brought in 6 KB of float printing.
#[inline]
pub(crate) fn clamp_f32(x: f32, min: f32, max: f32) -> f32 {
    assert!(min <= max, "clamp: min > max, or either was NaN");
    let mut x = x;
    if x < min {
        x = min;
    }
    if x > max {
        x = max;
    }
    x
}

pub use calibration::{
    GyroBiasConfig, GyroBiasEstimator, MountMatrix, VENUS_DEFAULT_MOUNT_EULER_DEG,
};
pub use driver::{
    HW_TAP_COOLDOWN_US, HardwareTapDebouncer, HardwareTapEvent, ICM_INVALID_SAMPLE_SENTINEL,
    ImuDriver, ImuError, ImuKind, ImuPower, RawImuSample, SimGestureBurst, SimMotionProfile,
    SimulatedMotionSource, decode_icm45608_accel, decode_icm45608_sample, icm_sreg_ctrl_little_endian,
    icm_tap_min_jerk_for_sensitivity, lsm_tap_threshold_for_sensitivity,
};
pub use gestures::{
    GestureConfig, GestureEngine, GestureEvent, WakeMode,
};
pub use headup::{HeadGesture, HeadUpConfig, HeadUpDetector};
pub use stabilizer::{
    Attitude, HudOffset, SpatialStabilizer, StabilizerConfig, DEFAULT_FOV_H_DEG,
    DEFAULT_HW_ROW_CENTER, DEFAULT_HW_ROW_MAX, DEFAULT_PANEL_WIDTH_PX, DEFAULT_PX_PER_DEG,
    YAW_DEADZONE_HIGH_DPS, YAW_DEADZONE_LOW_DPS, wrap_deg_180,
};

#[cfg(all(test, not(target_arch = "arm")))]
mod host_test_shims {
    use core::task::Waker;

    // `io-local-hal` exports Cortex-M SysTick IRQ handlers that reference `critical-section`
    // and `embassy-executor-timer-queue`. Provide no-op host test shims so
    // `cargo test -p io-local-imu --target x86_64-pc-windows-msvc` links without a Cortex-M runtime.
    #[unsafe(no_mangle)]
    pub extern "C" fn _critical_section_1_0_acquire() {}

    #[unsafe(no_mangle)]
    pub extern "C" fn _critical_section_1_0_release() {}

    #[unsafe(no_mangle)]
    pub fn __embassy_time_queue_item_from_waker(_waker: &Waker) -> *mut () {
        core::ptr::null_mut()
    }
}
