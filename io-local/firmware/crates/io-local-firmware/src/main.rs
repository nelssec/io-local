#![no_std]
#![no_main]

mod app_set;
mod battery_care;
mod black_box;
mod charge_feed;
mod clock;
mod compass;
mod deep;
mod display_care;
mod events;
mod dash;
mod extra_memory;
mod font_loader;
mod heard;
mod held;
mod hosted_head;
mod kept;
mod link_ends;
mod marks;
mod mic_blocks;
mod mic_capture;
mod mic_clip;
mod mic_live;
mod mirror;
mod pace;
mod power_log;
mod prompter;
mod radio_care;
mod rest;
mod audio_store;
mod saved;
mod store_backup;
mod todo_list;
mod wearer;

use core::cell::UnsafeCell;
use core::fmt::Write as _;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_futures::yield_now;
use embassy_time::{Duration, Timer};
use libm::fabsf;
use io_local_app_sdk::{AppId, AppRegistry, DARK_LUX};
use io_local_boot as _; // Links BES v5 header, vector table, SP805 watchdog, MPU, ITCM analog_boot, panic handler
use io_local_bt::{BleAppEvent, BtController, BtState, DiagProvider, rnlink};
use io_local_display::start::{After, PanelStart};
use io_local_display::{
    DisplayController, Eye, MARGIN_LEFT_BYTES, STRIDE, VIEWPORT_HEIGHT, take_stereo_buffers,
};
use io_local_font::TtfFont;
use io_local_gpu::{DitherMode, Gpu25DCanvas, GpuError, GpuFrameStats};
use io_local_gpu_backend::Gc265Backend;
use io_local_hal::i2c::I2cBus;
use io_local_hal::log_println;
use io_local_hal::uart::Places;
use io_local_imu::{
    GestureConfig, GestureEngine, GestureEvent, HardwareTapDebouncer, ImuDriver, ImuKind,
    MountMatrix, SimMotionProfile, SpatialStabilizer, StabilizerConfig, WakeMode as ImuWakeMode,
};
use io_local_protocol::AppPayload;
use io_local_protocol::alerts::AlertRulesMessage;
use io_local_protocol::music::MusicMessage;
use io_local_protocol::notify::NotifyMessage;
use io_local_protocol::system::SystemMessage;
use io_local_sensors::{HoldClickSuppressor, InputEvent, SensorHub, is_button_pressed};
use io_local_shell::{HardwareSetting, IoLocalShell, PowerState, ShellInput, ShellOutbound};
use io_local_ui::StereoPainter;
use io_local_ui::timing::{First, Of, Parts, Timing};
use io_local_ui::warm::{self, WarmUp};

use crate::app_set::IoLocalAppSet;
use crate::events::{
    BLE_OUTBOUND_CH, BleOutbound, CROWN_LEVEL_ATOMIC, FAST_OTA_ACTIVE, HOSTED_MOTION_ATOMIC, IMU_NEED_MOTION_ATOMIC, IMU_WHO_AM_I,
    OS_EVENT_CH, OsEvent, SCREEN_ACTIVE_ATOMIC, TAP_SENS_ATOMIC, TEMPLE_OPEN_ATOMIC,
    WAKE_ANGLE_ATOMIC, WAKE_MODE_ATOMIC, distance_preset_from_u8, post_ble_outbound, post_os_event,
    snapshot_diag, update_diag,
};
use crate::font_loader::{
    FirmwareFontData, GraphicsBuffers, init_graphics_buffers, mount_offline_font,
};

/// Automatic trial rollback timeout (`None` = disabled / unlimited runtime).
/// Feature `test-short-trial` enables a 2.5 s timeout ONLY for automated Renode rollback tests.
#[cfg(not(feature = "test-short-trial"))]
const TRIAL_DURATION_MS: Option<u64> = None;
#[cfg(feature = "test-short-trial")]
const TRIAL_DURATION_MS: Option<u64> = Some(2_500);

/// How long io-local must run before it tells the boot switcher to start it again on the next boot.
const KEEP_IO_LOCAL_AFTER_MS: u64 = 60_000;

// A microphone test may change things only well after io-local has asked to be started again, so
// that a hang while it does ends in io-local with the test switched off, not in stock.
const _: () = assert!(mic_capture::CHANGE_AFTER_MS >= KEEP_IO_LOCAL_AFTER_MS + 10_000);

/// Critical low-battery threshold (%) at which io-local cleanly rolls back to Stock.
const CRITICAL_LOW_BATTERY_PCT: u8 = 10;
/// Critical minimum cell voltage (mV) backup threshold alongside percentage check.
const CRITICAL_LOW_BATTERY_MV: u16 = 3_350;
/// Consecutive 500 ms watchdog beats (1.5 s) required to debounce critical low-battery rollback.
const LOW_BATTERY_DEBOUNCE_BEATS: u8 = 3;

/// Maximum Rust payload staged in DTCM RAM for 5-second BLE Fast Rust OTA (`512 KiB`,
/// fits well inside the 760 KiB `0x30A9_C000..0x30B5_A000` NOR slot).
// As large as the slot it is written to, so that any build that fits the glasses can be sent to
// them over the link by the firmware already running, without going back to the stock firmware.
const FAST_OTA_MAX_RAM_BYTES: usize = io_local_boot::fast_ota::FAST_OTA_SLOT_MAX as usize;
const FAST_OTA_CHUNK_HINT: usize = 200;
const FAST_OTA_WIN_HINT: usize = 8;

/// Build identifier surfaced in `0x09 kind=1 OsVersion` and `0xF3 kind=3 BootStatus`.
const IO_LOCAL_OS_VERSION: &str = match option_env!("IO_LOCAL_OS_VERSION") {
    Some(v) => v,
    None => "io-local 0.2.0",
};

/// Hold duration (ms) before the smooth 0.85s Long-Press Exit Charge Ring engages.
const HOLD_CHARGE_DELAY_MS: u64 = 220;

static mut EXECUTOR: MaybeUninit<embassy_executor::raw::Executor> = MaybeUninit::uninit();
static mut FAST_OTA_BUF: [u8; FAST_OTA_MAX_RAM_BYTES] = [0u8; FAST_OTA_MAX_RAM_BYTES];

/// The update staging buffer and its size, for what may lie in it while no update is received. An
/// update tells each of those first (`give_up_buffer` in `mic_clip`, `mic_live` and `mirror`).
fn staging() -> (*mut u8, usize) {
    (core::ptr::addr_of_mut!(FAST_OTA_BUF) as *mut u8, FAST_OTA_MAX_RAM_BYTES)
}

struct StaticApps(UnsafeCell<MaybeUninit<IoLocalAppSet>>);
unsafe impl Sync for StaticApps {}

struct StaticShell(UnsafeCell<MaybeUninit<IoLocalShell>>);
unsafe impl Sync for StaticShell {}

static OS_APPS_SLOT: StaticApps = StaticApps(UnsafeCell::new(MaybeUninit::uninit()));
static OS_SHELL_SLOT: StaticShell = StaticShell(UnsafeCell::new(MaybeUninit::uninit()));
static OS_RUNTIME_TAKEN: AtomicBool = AtomicBool::new(false);

/// Construct [`IoLocalAppSet`] and [`IoLocalShell`] in static `.bss` storage inside a `#[inline(never)]`
/// helper so LLVM never hoists one-time initialization temporaries into `display_ui_task`'s
/// persistent async state-machine frame on every poll.
#[inline(never)]
fn init_os_runtime() -> (&'static mut IoLocalAppSet, &'static mut IoLocalShell) {
    assert!(
        OS_RUNTIME_TAKEN
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok(),
        "OS runtime already initialized"
    );
    unsafe {
        let apps = IoLocalAppSet::init_in_place(&mut *OS_APPS_SLOT.0.get());
        let shell_slot = &mut *OS_SHELL_SLOT.0.get();
        let shell = shell_slot.write(IoLocalShell::new_active(apps));
        // The dashboard is what the glasses start on, wake to and come back to; the hub of
        // tiles is never shown. Settings are in the app menu.
        shell.set_home(io_local_app_sdk::AppId::Dashboard, apps);
        (apps, shell)
    }
}

// ============================================================================
// BLE 0xF3 Remote Diagnostics & Fast Rust OTA Provider (100% Preserved)
// ============================================================================
#[derive(Default)]
struct FastOtaState {
    active: bool,
    expected_size: u32,
    expected_crc32: u32,
    expected_sha256: [u8; 32],
    received: u32,
}

#[derive(Default)]
struct IoLocalDiagProvider {
    ota: FastOtaState,
}

impl IoLocalDiagProvider {
    fn abort_ota(&mut self) {
        self.ota.active = false;
        self.ota.received = 0;
        FAST_OTA_ACTIVE.store(false, Ordering::Relaxed);
    }
}

impl DiagProvider for IoLocalDiagProvider {
    fn os_version(&self) -> &str {
        IO_LOCAL_OS_VERSION
    }

    fn battery_level_pct(&self) -> u8 {
        snapshot_diag().min_battery_pct().unwrap_or(82)
    }

    fn can_end_trial(&self) -> bool {
        true
    }

    fn write_boot_status_json(&mut self, out: &mut heapless::String<384>) {
        let (now_rec, prev_rec) = io_local_boot::read_boot_records();
        let analog = io_local_boot::last_analog_report();
        let (profile, rem_s) = match TRIAL_DURATION_MS {
            Some(dur) => ("TRIAL TIMED", io_local_boot::trial_remaining_ms(dur) / 1000),
            None => ("UNLIMITED", 0),
        };
        let prev_reason = prev_rec.map(|r| r.reason).unwrap_or(0);
        let _ = write!(
            out,
            "{{\"os\":\"{}\",\"profile\":\"{}\",\"left\":{},\"mpu\":{},\"radio_blob\":{},\"fast_ota\":{},\"analog\":\"{}\",\"now\":{{\"boot\":{},\"stage\":{},\"chip\":{},\"pmu\":{},\"otav\":{},\"att\":{}}},\"last\":{{\"reason\":{}}}}}",
            IO_LOCAL_OS_VERSION,
            profile,
            rem_s,
            io_local_boot::mpu::is_enabled(),
            io_local_bt::has_embedded_radio_blob(),
            io_local_boot::guard::is_mux_trial(),
            analog.state.as_str(),
            now_rec.boot_count,
            now_rec.stage,
            now_rec.chip_id,
            now_rec.pmu_id,
            now_rec.otav_state,
            now_rec.otav_attempts,
            prev_reason
        );
    }

    fn read_ram_log_chunk(&mut self, from: u32, buf: &mut [u8]) -> (usize, bool) {
        let (_actual_from, read_len, has_more) =
            io_local_boot::read_ram_log_chunk(from as usize, buf);
        (read_len, has_more)
    }

    fn write_telemetry_json(&mut self, out: &mut heapless::String<384>) {
        let st = snapshot_diag();
        let _ = write!(
            out,
            "{{\"up_ms\":{},\"app\":{},\"page\":{},\"pwr\":{},\"crown\":{},\"bat_l\":{},\"bat_r\":{},\"mv\":{},\"dist\":\"{}\",\"disp_px\":{},\"temple_open\":{},\"lux\":{},\"imu_p\":{},\"imu_r\":{},\"fps\":{}.{},\"frame_us\":{},\"gpu_hw\":{},\"gpu_id\":{},\"build_us\":{},\"gpu_us\":{},\"pack_us\":{},\"scan_us\":{},\"gpu_draws\":{},\"font\":{}}}",
            io_local_hal::time::now_ms(),
            st.active_app,
            st.active_app,
            st.power_state,
            st.crown_pos,
            st.battery_left_pct,
            st.battery_right_pct,
            st.battery_mv,
            st.distance_mode.short_label(),
            st.distance_mode.disparity_px(),
            st.temple_open,
            st.light_lux,
            Places(st.imu_pitch_deg, 1),
            Places(st.imu_roll_deg, 1),
            st.fps_x10 / 10,
            st.fps_x10 % 10,
            st.frame_total_us,
            st.gpu_hw,
            st.gpu_chip_id,
            st.gpu_last_build_us,
            st.gpu_last_us,
            st.gpu_last_pack_us,
            st.disp_last_scan_us,
            st.gpu_last_draws,
            st.font_ready
        );
    }

    fn fast_ota_begin(
        &mut self,
        size: u32,
        crc32: u32,
        sha256: &[u8; 32],
        out: &mut heapless::String<160>,
    ) {
        self.abort_ota();
        if !io_local_boot::guard::is_beside_stock() {
            let _ = out.push_str("{\"ok\":0,\"err\":\"not_mux\"}");
            return;
        }
        let min_sz = io_local_boot::fast_ota::FAST_OTA_MIN_SIZE;
        let max_sz = (FAST_OTA_MAX_RAM_BYTES as u32).min(io_local_boot::fast_ota::FAST_OTA_SLOT_MAX);
        if !(min_sz..=max_sz).contains(&size) || (size & 3) != 0 {
            let _ = write!(out, "{{\"ok\":0,\"err\":\"bad_size\",\"max\":{}}}", max_sz);
            return;
        }
        if let Some(bat) = snapshot_diag().min_battery_pct()
            && bat < 20
        {
            let _ = write!(out, "{{\"ok\":0,\"err\":\"low_battery\",\"bat\":{}}}", bat);
            return;
        }

        self.ota = FastOtaState {
            active: true,
            expected_size: size,
            expected_crc32: crc32,
            expected_sha256: *sha256,
            received: 0,
        };
        // The staging buffer holds what the microphone heard: an update takes it back, and
        // the microphone's reader stops.
        mic_clip::give_up_buffer();
        mic_live::give_up_buffer();
        mirror::give_up_buffer();
        extra_memory::end_touch();
        FAST_OTA_ACTIVE.store(true, Ordering::Relaxed);
        extra_memory::look();
        // power: full pace for the whole update, from before its first piece.
        pace::update_begins();
        io_local_boot::watchdog_feed();
        log_println!(
            "[OTA] Fast Rust OTA begin: size={} B crc32=0x{:08X}",
            size,
            crc32
        );
        let _ = write!(
            out,
            "{{\"ok\":1,\"max\":{},\"chunk\":{},\"win\":{}}}",
            max_sz, FAST_OTA_CHUNK_HINT, FAST_OTA_WIN_HINT
        );
    }

    fn fast_ota_data(
        &mut self,
        offset: u32,
        data: &[u8],
        want_ack: bool,
        out: &mut heapless::String<128>,
    ) -> bool {
        if !self.ota.active {
            let _ = out.push_str("{\"ok\":0,\"err\":\"not_active\"}");
            return true;
        }
        io_local_boot::watchdog_feed();
        if offset == self.ota.received {
            let Some(end) = offset.checked_add(data.len() as u32) else {
                let _ = write!(out, "{{\"ok\":0,\"next\":{}}}", self.ota.received);
                return true;
            };
            if end > self.ota.expected_size || (end as usize) > FAST_OTA_MAX_RAM_BYTES {
                let _ = write!(
                    out,
                    "{{\"ok\":0,\"err\":\"overflow\",\"next\":{}}}",
                    self.ota.received
                );
                return true;
            }
            unsafe {
                let dst = core::ptr::addr_of_mut!(FAST_OTA_BUF) as *mut u8;
                core::ptr::copy_nonoverlapping(data.as_ptr(), dst.add(offset as usize), data.len());
            }
            self.ota.received = end;
            if want_ack || self.ota.received == self.ota.expected_size {
                let _ = write!(out, "{{\"ok\":1,\"next\":{}}}", self.ota.received);
                return true;
            }
            false
        } else if offset < self.ota.received {
            if want_ack {
                let _ = write!(out, "{{\"ok\":1,\"next\":{}}}", self.ota.received);
                return true;
            }
            false
        } else {
            let _ = write!(out, "{{\"ok\":0,\"next\":{}}}", self.ota.received);
            true
        }
    }

    fn fast_ota_commit(&mut self, out: &mut heapless::String<160>) -> Option<(u32, u32)> {
        if !self.ota.active {
            let _ = out.push_str("{\"ok\":0,\"err\":\"not_active\"}");
            return None;
        }
        if self.ota.received != self.ota.expected_size {
            let _ = write!(
                out,
                "{{\"ok\":0,\"err\":\"incomplete\",\"got\":{},\"want\":{}}}",
                self.ota.received, self.ota.expected_size
            );
            return None;
        }
        let len = self.ota.expected_size as usize;
        let staged: &[u8] = unsafe {
            core::slice::from_raw_parts(core::ptr::addr_of!(FAST_OTA_BUF) as *const u8, len)
        };
        let hdr_crc = match io_local_boot::fast_ota::validate_staged_payload(staged) {
            Ok(c) => c,
            Err(reason) => {
                self.abort_ota();
                let _ = write!(out, "{{\"ok\":0,\"err\":\"{}\"}}", reason);
                return None;
            }
        };
        if hdr_crc != self.ota.expected_crc32 {
            self.abort_ota();
            let _ = out.push_str("{\"ok\":0,\"err\":\"begin_crc32_mismatch\"}");
            return None;
        }
        let mut hasher = io_local_bt::link_service::Sha256::new();
        hasher.update(staged);
        let actual_sha = hasher.finalize();
        if actual_sha != self.ota.expected_sha256 {
            self.abort_ota();
            let _ = out.push_str("{\"ok\":0,\"err\":\"sha256_mismatch\"}");
            return None;
        }

        let _ = write!(
            out,
            "{{\"ok\":1,\"flashing\":1,\"size\":{},\"crc32\":{}}}",
            self.ota.expected_size, hdr_crc
        );
        Some((self.ota.expected_size, hdr_crc))
    }

    fn audio_control(&mut self, on: Option<bool>, json: &mut heapless::String<192>) -> bool {
        mic_live::control(on, FAST_OTA_ACTIVE.load(Ordering::Relaxed), json);
        // power: how the switches stand goes with the answer, if there is room for it.
        let mut power = heapless::String::<16>::new();
        let _ = core::fmt::Write::write_fmt(&mut power, format_args!(",\"pw\":{}}}", pace::flags()));
        if pace::told() && json.ends_with('}') && json.len() + power.len() <= json.capacity() {
            json.pop();
            let _ = json.push_str(&power);
        }
        true
    }

    fn power_switches(&mut self, slow_clock: Option<bool>, radio_sleep: Option<bool>) {
        if slow_clock.is_some() || radio_sleep.is_some() {
            pace::named();
        }
        if let Some(on) = slow_clock {
            pace::allow(on);
        }
        if let Some(on) = radio_sleep {
            pace::allow_radio_sleep(on);
        }
    }

    fn folded_trials(&mut self, deeper: Option<bool>, deep_min: Option<u32>) {
        if deeper.is_some() || deep_min.is_some() {
            pace::named();
        }
        deep::phone(deeper, deep_min);
    }

    fn audio_push(&mut self, push: Option<bool>, boot: Option<u32>, ack: Option<u32>) {
        mic_live::push_settings(push, boot, ack);
    }

    fn compass_mark(&mut self, meta: &[u8], json: &mut heapless::String<192>, data: &mut heapless::String<400>) -> bool {
        compass::link(meta, json, data);
        true
    }

    fn held(&mut self, keep: bool, json: &mut heapless::String<192>, data: &mut [u8; io_local_bt::link_service::MIC_CLIP_CHUNK]) -> Option<usize> {
        Some(held::answer(keep, json, data))
    }

    fn memory(&mut self, step: Option<u32>, json: &mut heapless::String<192>) -> bool {
        extra_memory::answer(step, json);
        true
    }

    fn wearer(&mut self, on: Option<bool>, json: &mut heapless::String<192>) -> bool {
        wearer::answer(on, json);
        true
    }

    fn mic_blocks(&mut self, on: Option<bool>, json: &mut heapless::String<192>) -> bool {
        mic_blocks::answer(on, json);
        true
    }

    fn audio_read(
        &mut self,
        boot: u32,
        ack: u32,
        seq: u32,
        off: u32,
        json: &mut heapless::String<192>,
        data: &mut [u8; io_local_bt::MIC_CLIP_CHUNK],
    ) -> Option<usize> {
        Some(mic_live::read((boot, ack, seq, off), json, data))
    }

    fn store_request(
        &mut self,
        kind: u32,
        meta: &[u8],
        json: &mut heapless::String<192>,
        data: &mut [u8; io_local_storage::backup::CHUNK],
    ) -> Option<usize> {
        Some(store_backup::answer(IO_LOCAL_OS_VERSION, kind, meta, json, data))
    }
}

// ============================================================================
// Task 1: Watchdog, Trial / Low-Battery Safety Guard & [SYS] Telemetry
// ============================================================================
#[embassy_executor::task]
async fn watchdog_task() {
    let mut beat: u32 = 0;
    let mut low_bat_streak: u8 = 0;
    let mut rearm_tried = false;
    let mut resting = false;
    loop {
        io_local_boot::watchdog_feed();
        black_box::beat(FAST_OTA_ACTIVE.load(Ordering::Relaxed));
        link_ends::beat();
        radio_care::beat();

        // io-local has now run for a minute: tell the boot switcher to start it again next time.
        // Before this point any reset, crash or hang falls back to stock.
        if !rearm_tried
            && io_local_boot::is_real_trial()
            && io_local_boot::guard::trial_elapsed_ms() >= KEEP_IO_LOCAL_AFTER_MS
        {
            rearm_tried = true;
            let armed = io_local_boot::rearm_boot_latch();
            log_println!("[BOOT] start io-local on the next boot: {}", if armed { "armed" } else { "NOT armed" });
        }

        if let Some(dur) = TRIAL_DURATION_MS
            && io_local_boot::is_real_trial()
            && io_local_boot::trial_expired(dur)
        {
            log_println!("[TRIAL] trial window reached -> clean reset to stock fallback");
            io_local_boot::end_trial_and_rollback();
        }

        #[cfg(feature = "test-fault")]
        if beat >= 2 {
            log_println!(
                "[TEST] injecting deliberate panic/fault to verify automatic stock recovery"
            );
            panic!("deliberate test-fault rollback verification");
        }

        #[cfg(feature = "test-hang")]
        if beat >= 2 {
            log_println!("[TEST] injecting deliberate masked hang to verify SP805 watchdog reset");
            cortex_m::interrupt::disable();
            loop {
                core::hint::spin_loop();
            }
        }

        let st = snapshot_diag();
        let low_soc = st
            .min_battery_pct()
            .is_some_and(|pct| pct <= CRITICAL_LOW_BATTERY_PCT);
        // Only engage voltage backup rollback if SOC is unavailable or already <= 20%,
        // and reject implausible < 2500 mV register glitches so a healthy battery pack never
        // false-triggers rollback on real silicon.
        let low_mv = st.battery_valid
            && st.battery_mv >= 2_500
            && st.battery_mv < CRITICAL_LOW_BATTERY_MV
            && st.min_battery_pct().is_none_or(|pct| pct <= 20);
        if low_soc || low_mv {
            low_bat_streak = low_bat_streak.saturating_add(1);
            if low_bat_streak >= LOW_BATTERY_DEBOUNCE_BEATS {
                if !resting {
                    resting = true;
                    log_println!(
                        "[TRIAL] critical low battery (L={}% R={}% {}mV) -> display off until charged",
                        st.battery_left_pct,
                        st.battery_right_pct,
                        st.battery_mv
                    );
                    // Going back to stock here would cost a reinstall for every flat battery.
                    // Switch the display off and wait for the charger instead.
                    io_local_boot::display_emergency_off();
                }
            }
        } else {
            low_bat_streak = 0;
            if resting && st.min_battery_pct().is_some_and(|pct| pct >= CRITICAL_LOW_BATTERY_PCT + 5) {
                log_println!("[SYS] battery recovered -> restarting to bring the display back");
                io_local_boot::soc_reset(false);
            }
        }

        // The compact [SYS] line (the watchdog is fed at 2 Hz): every 10 s while the display is
        // on and once a minute while it is off, so that it does not push everything else out
        // of the short log kept in memory; every second with the "Debug HUD" setting on.
        let every: u32 = if st.debug_hud {
            2
        } else if st.power_state == 0 {
            120
        } else {
            20
        };
        if beat % every == 0 {
            let pwr_str = match st.power_state {
                0 => "OFF",
                1 => "GLANCE",
                _ => "ACT",
            };
            let app_str = match AppId::from_u8(st.active_app) {
                Some(AppId::Hub) => "Hub",
                Some(AppId::Nav) => "Nav",
                Some(AppId::Music) => "Mus",
                Some(AppId::Settings) => "Set",
                Some(AppId::Dashboard) => "Dash",
                Some(AppId::Hosted) => "Host",
                Some(AppId::Prompter) => "Pro",
                None => "?",
            };
            let mut gpu_tag: heapless::String<44> = heapless::String::new();
            if st.gpu_hw {
                let _ = write!(
                    gpu_tag,
                    "HW(b={} g={} p={} s={})",
                    st.gpu_last_build_us, st.gpu_last_us, st.gpu_last_pack_us, st.disp_last_scan_us
                );
            } else {
                let _ = gpu_tag.push_str("OFF");
            }
            log_println!(
                "[SYS] up={}ms app={} pwr={} dist={} bat={}%/{}% ble={} imu=({},{}) fps={}.{} font={} gpu={}",
                io_local_hal::time::now_ms(),
                app_str,
                pwr_str,
                st.distance_mode.short_label(),
                st.battery_left_pct,
                st.battery_right_pct,
                st.ble_status,
                Places(st.imu_pitch_deg, 1),
                Places(st.imu_roll_deg, 1),
                st.fps_x10 / 10,
                st.fps_x10 % 10,
                if st.font_ready { "TTF" } else { "ASC" },
                gpu_tag.as_str(),
            );
        }

        beat = beat.wrapping_add(1);
        Timer::after(Duration::from_millis(500)).await;
    }
}

// ============================================================================
// Task 2: Cancel-Safe Bidirectional BLE 0xB81D, io-local-protocol & 0xF3 Diag
// ============================================================================
fn sync_bt_diag_state(bt: &BtController) {
    let st = bt.state();
    update_diag(|s| {
        s.ble_connected = st == BtState::Connected;
        s.ble_status = match st {
            BtState::Connected => "CONN",
            BtState::Advertising => "ADV",
            BtState::ControllerReady => "HCI",
            BtState::Uninitialized => "OFF",
        };
    });
}

/// Before a restart the glasses chose (an update, or going back to stock), end the link
/// properly, so the phone looks for the glasses again at once and not after its silence timer.
/// The answer to the phone's last message gets 150 ms to leave first.
async fn hang_up_before_restart(bt: &mut io_local_bt::BtController, ev: &BleAppEvent) {
    if matches!(ev, BleAppEvent::FastOtaCommitReady { .. } | BleAppEvent::EndTrialRequested) {
        Timer::after(Duration::from_millis(150)).await;
        link_ends::lost(io_local_bt::link_ends::RESTART);
        bt.hang_up().await;
    }
}

async fn handle_ble_app_event(ev: BleAppEvent, diag: &mut IoLocalDiagProvider) {
    match ev {
        BleAppEvent::Connected { handle } => {
            diag.abort_ota();
            log_println!("[BT] BLE connected handle=0x{:04X}", handle);
            link_ends::came();
            post_os_event(OsEvent::BleConnected(true));
        }
        BleAppEvent::Disconnected { handle, reason } => {
            diag.abort_ota();
            log_println!(
                "[BT] BLE disconnected handle=0x{:04X} reason=0x{:02X}",
                handle,
                reason
            );
            link_ends::lost(reason);
            dash::link_lost();
            io_local_app_dashboard::from_phone(io_local_app_dashboard::FromPhone::Lost);
            post_os_event(OsEvent::BleConnected(false));
        }
        BleAppEvent::Registered { phone_id } => {
            log_println!(
                "[BT] RNLink guest registered phone={:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                phone_id[0],
                phone_id[1],
                phone_id[2],
                phone_id[3],
                phone_id[4],
                phone_id[5]
            );
            post_os_event(OsEvent::BleConnected(true));
        }
        // Not a line for each piece of the log that is read: a phone reads it in hundreds, and
        // they pushed out what it came for. The ends of the link go in, once for each reading.
        BleAppEvent::DiagRequest(io_local_bt::link_service::DiagKind::RamLog { .. }) => link_ends::log_is_read(),
        BleAppEvent::DiagRequest(kind) => {
            log_println!("[BT] 0xF3 diag served: {:?}", kind);
        }
        BleAppEvent::EndTrialRequested => {
            log_println!("[BT] 0xF3 EndTrial requested by companion -> rolling back in 250ms");
            extra_memory::end_touch();
            saved::flush("going back to stock");
            Timer::after(Duration::from_millis(250)).await;
            io_local_boot::end_trial_and_rollback();
        }
        BleAppEvent::FastOtaCommitReady { size, crc32 } => {
            log_println!(
                "[OTA] Fast Rust OTA verified ({} B, CRC=0x{:08X}) -> flashing NOR in 200ms",
                size,
                crc32
            );
            Timer::after(Duration::from_millis(200)).await;
            // The last before the update is written: nothing runs until the restart.
            charge_feed::poke();
            let src_ptr = core::ptr::addr_of!(FAST_OTA_BUF) as *const u8;
            unsafe {
                io_local_boot::fast_ota::commit_and_reboot(src_ptr, size, crc32);
            }
        }
        BleAppEvent::DashboardSync { field: io_local_bt::dashboard_wire::FIELD_MARKED, value, .. } => {
            if let Some(at) = io_local_bt::dashboard_wire::marked(value.as_slice()) {
                post_os_event(OsEvent::MarkTaken(at));
            }
        }
        BleAppEvent::DashboardSync {
            field,
            index,
            count,
            rev,
            value,
        } => {
            // Timers are counted from the moment they are heard of.
            io_local_app_dashboard::uptime(io_local_hal::time::now_ms() as u32);
            // A card, a job or something to remember gets a banner every time: over whatever is
            // being looked at, and waking the display if it is asleep. A newer one, or more of
            // the same one, takes the place of the one showing and is given its whole time. What
            // is merely heard never does.
            show_card(io_local_app_dashboard::update_for_banner(field, index, count, rev, value.as_slice()));
        }
        BleAppEvent::PhoneNotification(seen) => {
            // Kept as well as shown, so one that was missed can be read later. How old it is by
            // then is counted from now.
            io_local_app_dashboard::uptime(io_local_hal::time::now_ms() as u32);
            clock::tell_dashboard();
            if let io_local_bt::ancs::PhoneAlert::From(one) = &seen {
                if io_local_app_dashboard::reply_from(one) {
                    post_ble_outbound(BleOutbound::Reply { uid: one.uid });
                }
            } else if let Some(banner) = io_local_app_dashboard::phone_alert(&seen) {
                post_os_event(OsEvent::NotifyMsg(banner));
            }
        }
        BleAppEvent::AppMessage { business, payload } => match business {
            rnlink::Business::System => match SystemMessage::decode(payload.as_slice()) {
                Ok(msg) if clock::message(&msg) => {}
                Ok(msg) => post_os_event(OsEvent::SystemMsg(msg)),
                Err(e) => log_println!("[BT] 0x0F decode err {:?} ({}B)", e, payload.len()),
            },
            rnlink::Business::Notification => match NotifyMessage::decode(payload.as_slice()) {
                Ok(msg) => post_os_event(OsEvent::NotifyMsg(msg)),
                Err(e) => log_println!("[BT] 0x15 decode err {:?} ({}B)", e, payload.len()),
            },
            rnlink::Business::NativeAppData if dash::message(payload.as_slice()) || mirror::message(payload.as_slice()) || prompter::message(payload.as_slice()) => {}
            rnlink::Business::NativeAppData => match AppPayload::decode(payload.as_slice()) {
                Ok(msg) => post_os_event(OsEvent::AppMsg(msg)),
                Err(e) => log_println!("[BT] 0xF1 decode err {:?} ({}B)", e, payload.len()),
            },
            other => {
                log_println!("[BT] RNLink msg biz={:?} len={}B", other, payload.len());
            }
        },
    }
}

/// How far up the wearer looked when the motion sensor was last read: tenths of a degree in the
/// upper half, and when that was, in tenths of a second, in the lower.
static HEAD_NOW: AtomicU32 = AtomicU32::new(0);

/// How far up the wearer looks, tenths of a degree, if that was read in the last second.
fn head_now() -> Option<i16> {
    let read = HEAD_NOW.load(Ordering::Relaxed);
    let now = (io_local_hal::time::now_us() / 100_000) as u16;
    (read != 0 && now.wrapping_sub(read as u16) <= 10).then_some((read >> 16) as i16)
}

/// Put up a banner of the glasses' own.
#[inline(never)]
fn show_card(banner: Option<io_local_app_dashboard::CardBanner>) {
    if let Some(banner) = banner {
        post_os_event(OsEvent::NotifyMsg(NotifyMessage::Toast(io_local_shell::own_card_toast(banner.title, banner.words.as_str(), banner.ms))));
    }
}

/// Which way the head points, yaw and pitch in degrees, as last read for the display that is on.
fn head_way() -> Option<(f32, f32)> {
    head_now()?;
    let read = events::snapshot_diag();
    Some((read.imu_yaw_deg, read.imu_pitch_deg))
}

/// The shell's own step, for the time since the last, told how the head is held if something
/// shows that depends on it. The clock goes on by however long the display slept; what moves,
/// by 0.30 s at most.
#[inline(never)]
fn step_shell(shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, last_tick_us: &mut u64, timing: &mut Timing, app_seen: &mut AppId) {
    let now_us = io_local_hal::time::now_us();
    let raw_dt_s = (now_us.wrapping_sub(*last_tick_us) as f32) * 1e-6;
    let dt_s = raw_dt_s.clamp(0.0, 0.30);
    *last_tick_us = now_us;
    shell.set_now_ms((now_us / 1_000) as u32);
    clock::tell(shell);
    if raw_dt_s > dt_s {
        shell.advance_clock(raw_dt_s - dt_s);
    }
    shell.set_head(if shell.wants_head() { head_way() } else { None });
    shell.tick(dt_s, apps);
    note_began(timing, app_seen, shell);
}

/// The head's angles as they are, for the read-out in the corner while it is on.
#[inline(never)]
fn fresh_angles(shell: &mut IoLocalShell) {
    let d = snapshot_diag();
    let sys = shell.system_mut();
    if d.imu_yaw_deg.is_finite() {
        sys.imu_yaw_x10 = (d.imu_yaw_deg * 10.0).clamp(-3600.0, 3600.0) as i16;
    }
    if d.imu_pitch_deg.is_finite() {
        sys.imu_pitch_x10 = (d.imu_pitch_deg * 10.0).clamp(-1800.0, 1800.0) as i16;
    }
}

async fn send_ble_outbound(bt: &mut BtController, msg: BleOutbound) {
    if FAST_OTA_ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    // Music: the phone itself takes the command, with or without Lens.
    if let BleOutbound::MusicControl(control) = &msg && bt.now_playing_ready() {
        use io_local_bt::ams::Command;
        use io_local_protocol::music::MusicControl;
        let (command, times) = match *control {
            MusicControl::TogglePlay => (Command::PlayPause, 1),
            MusicControl::Next => (Command::Next, 1),
            MusicControl::Prev => (Command::Previous, 1),
            MusicControl::VolumeDelta(steps) => (if steps > 0 { Command::Louder } else { Command::Quieter }, steps.unsigned_abs().min(4)),
        };
        bt.command_music(command, times).await;
        return;
    }
    // So is a button of a notification: the phone's own notification service takes it. A reply has it
    // asked whom the message is from; it comes here again when that is known, and goes to Lens.
    let pressed = match msg {
        BleOutbound::PressNotification { uid, positive } => Some((uid, Some(positive))),
        BleOutbound::Reply { uid } if io_local_app_dashboard::reply_asks() => Some((uid, None)),
        _ => None,
    };
    if let Some((uid, positive)) = pressed {
        if !bt.press_notification(uid, positive).await {
            if positive.is_some() {
                io_local_app_dashboard::from_phone(io_local_app_dashboard::FromPhone::Acted { uid, taken: false });
            } else {
                show_card(io_local_app_dashboard::reply_failed());
            }
        }
        return;
    }
    if !bt.is_notifications_enabled() {
        return;
    }
    // A reply is the longest: see `encode_reply`.
    let mut buf = [0u8; 224];
    let (biz, encoded) = match msg {
        BleOutbound::DashboardAction(action) => (
            rnlink::Business::AppUpdate,
            io_local_bt::dashboard_wire::encode_action(
                action.kind.wire_name(),
                action.index,
                action.rev,
                action.arg,
                &mut buf,
            )
            .map_err(|_| io_local_protocol::ProtoError::BufferTooSmall),
        ),
        BleOutbound::Mark(mark) => (
            rnlink::Business::AppUpdate,
            io_local_bt::dashboard_wire::encode_mark(mark.at, mark.age_s, &mut buf).map_err(|_| io_local_protocol::ProtoError::BufferTooSmall),
        ),
        BleOutbound::TodoAdd(add) => (
            rnlink::Business::AppUpdate,
            io_local_bt::dashboard_wire::encode_add(add.tag, add.at, &mut buf).map_err(|_| io_local_protocol::ProtoError::BufferTooSmall),
        ),
        BleOutbound::GlassesStatus(st) => (
            rnlink::Business::System,
            SystemMessage::GlassesStatus(st).encode(&mut buf),
        ),
        BleOutbound::SettingsSync(sync) => (
            rnlink::Business::System,
            SystemMessage::SettingsSync(sync).encode(&mut buf),
        ),
        BleOutbound::OwnSettings(own) => (
            rnlink::Business::System,
            SystemMessage::OwnSettings(own).encode(&mut buf),
        ),
        BleOutbound::Alarms => (
            rnlink::Business::System,
            SystemMessage::Alarms(io_local_protocol::alarms::AlarmsMessage::Told(clock::told())).encode(&mut buf),
        ),
        BleOutbound::AlertRules(rules) => (
            rnlink::Business::System,
            SystemMessage::AlertRules(AlertRulesMessage::Told { rules, head: head_now() }).encode(&mut buf),
        ),
        // Sent above, another way.
        BleOutbound::PressNotification { .. } => return,
        BleOutbound::Reply { .. } => match io_local_app_dashboard::reply_frame(&mut buf) {
            0 => return,
            len => (rnlink::Business::AppUpdate, Ok(len)),
        },
        BleOutbound::Hosted(reply) => (rnlink::Business::NativeAppData, reply.encode(&mut buf)),
        BleOutbound::HostedSamples => match hosted_head::message(&mut buf) {
            0 => return,
            len => (rnlink::Business::NativeAppData, Ok(len)),
        },
        BleOutbound::MusicControl(ctrl) => (
            rnlink::Business::NativeAppData,
            MusicMessage::Control(ctrl).encode(&mut buf),
        ),
        BleOutbound::Dashboards { part } => {
            let state = dash::state(part);
            buf[..state.len()].copy_from_slice(&state);
            (rnlink::Business::NativeAppData, Ok(state.len()))
        }
        BleOutbound::PrompterScripts { part } => {
            let state = prompter::state(part);
            buf[..state.len()].copy_from_slice(&state);
            (rnlink::Business::NativeAppData, Ok(state.len()))
        }
        BleOutbound::PrompterAnswer(answer) => {
            let answer = answer.encode();
            buf[..answer.len()].copy_from_slice(&answer);
            (rnlink::Business::NativeAppData, Ok(answer.len()))
        }
        BleOutbound::PrompterWhere(place) => {
            let place = place.encode();
            buf[..place.len()].copy_from_slice(&place);
            (rnlink::Business::NativeAppData, Ok(place.len()))
        }
        BleOutbound::DashboardAnswer(answer) => {
            let answer = answer.encode();
            buf[..answer.len()].copy_from_slice(&answer);
            (rnlink::Business::NativeAppData, Ok(answer.len()))
        }
        BleOutbound::AudioReady { head } => {
            let mut meta = heapless::String::<32>::new();
            let _ = core::fmt::Write::write_fmt(&mut meta, format_args!("{{\"head\":{}}}", head));
            (
                rnlink::Business::Telemetry,
                rnlink::encode_envelope(io_local_bt::AUDIO_READY_KIND, meta.as_bytes(), &[], &mut buf)
                    .map_err(|_| io_local_protocol::ProtoError::BufferTooSmall),
            )
        }
    };
    if let Ok(len) = encoded
        && let Err(e) = bt.send_rnlink_frame(biz, false, &buf[..len]).await
    {
        log_println!("[BT] outbound send err {:?} (biz={:?})", e, biz);
    }
}

#[embassy_executor::task]
async fn bluetooth_task() {
    log_println!(
        "[BT] starting controller | embedded_radio_blob={}",
        io_local_bt::has_embedded_radio_blob()
    );
    let mut bt = BtController::from_hardware();
    bt.follow_notifications(io_local_app_dashboard::FOLLOWED);
    match bt.init().await {
        Ok(info) => {
            io_local_boot::record_flight_slot(
                0xC0,
                0x5333_304F, // "S30O"
                (info.hci_version as u32)
                    | (if info.ble_advertising { 0x100 } else { 0 })
                    | ((info.vendor_hci_ok as u32) << 16)
                    | ((info.vendor_hci_total as u32) << 24),
                info.manufacturer as u32,
                info.hci_revision as u32,
            );
            log_println!(
                "[BT] online | hci_ver={} mfg=0x{:04X} adv={} state={:?}",
                info.hci_version,
                info.manufacturer,
                info.ble_advertising,
                bt.state()
            );
            update_diag(|s| s.ble_ready = true);
            sync_bt_diag_state(&bt);
        }
        Err(e) => {
            let (ecode, detail) = match e {
                io_local_bt::BtError::InvalidPacket => (0xEEEE_0001u32, 0u32),
                io_local_bt::BtError::TxTimeout => (0xEEEE_0002, 0),
                io_local_bt::BtError::Timeout => (0xEEEE_0003, 0),
                io_local_bt::BtError::HciStatus { opcode, status } => {
                    (0xEEEE_0004, ((opcode as u32) << 8) | (status as u32))
                }
                io_local_bt::BtError::MalformedEvent => (0xEEEE_0005, 0),
                io_local_bt::BtError::RadioLoad(_) => (0xEEEE_0006, 0),
            };
            io_local_boot::record_flight_slot(0xC0, 0x5333_3045, ecode, detail, 0);
            log_println!("[BT] init error: {:?}", e);
            black_box::note(io_local_bt::black_box::What::RadioFailed, 0);
            update_diag(|s| {
                s.ble_ready = false;
                s.ble_status = "ERR";
            });
        }
    }

    let mut diag = IoLocalDiagProvider::default();
    let mut prev_notify_enabled = bt.is_notifications_enabled();
    let mut phone_notifications = false;
    // power: when advertising quickly began with no phone there; after half a minute of it the
    // glasses advertise slowly until a phone has come and gone again.
    let mut quick_since_ms: Option<u64> = None;
    const QUICK_ADVERTISING_MS: u64 = 30_000;
    // A controller that says no three times is left advertising quickly until a phone has been.
    let mut pace_refused = 0u8;
    // Whether the glasses can be reached, and the controller's sleep between its events.
    let mut care = radio_care::Care::new();
    loop {
        if care.turn(&mut bt).await {
            // Set up afresh: advertising begins again at its quick pace.
            quick_since_ms = None;
            pace_refused = 0;
            prev_notify_enabled = bt.is_notifications_enabled();
            sync_bt_diag_state(&bt);
        }
        if let Some(now) = bt.take_now_playing() {
            io_local_app_dashboard::now_playing(now);
            post_os_event(OsEvent::NowPlaying);
        }
        // power: the folded trials (deep.rs): more events skipped while resting deeper, and
        // the link put away in deep sleep and brought back when the glasses are opened.
        bt.set_long_rest(deep::long_rest());
        let away = deep::link_off_wanted();
        if away != bt.link_off() || (away && !deep::link_is_off()) {
            let done = bt.set_link_off(away).await;
            deep::link_stands(away && done);
        }
        let slow_in_ms = match bt.advertising_pace() {
            // A change of pace a packet interrupted is finished first.
            Some(_) if bt.advertising_held() => Some(1_000),
            Some(false) if pace_refused >= 3 => None,
            Some(false) => {
                let now = io_local_hal::time::now_ms();
                Some((*quick_since_ms.get_or_insert(now) + QUICK_ADVERTISING_MS).saturating_sub(now).max(1))
            }
            Some(true) => None,
            None => {
                quick_since_ms = None;
                pace_refused = 0;
                None
            }
        };
        // Cancel-safe split: neither `wait_rx_or_link_work()` nor `BLE_OUTBOUND_CH.receive()` performs TX
        // or mutates controller state; both branches finish completely outside `select`.
        // bulk: nothing but an update goes to the phone while one is being received.
        io_local_bt::bulk::set_paused(FAST_OTA_ACTIVE.load(Ordering::Relaxed));
        let waited_from_ms = io_local_hal::time::now_ms();
        let woke = select(select(bt.wait_rx_or_link_work(), BLE_OUTBOUND_CH.receive()), async {
            // A folded trial changing what it wants of the link ends the wait as well.
            match slow_in_ms {
                Some(ms) => {
                    let _ = select(Timer::after(Duration::from_millis(ms)), deep::link_nudged()).await;
                }
                None => deep::link_nudged().await,
            }
        })
        .await;
        let woke = match woke {
            Either::First(woke) => woke,
            Either::Second(()) => {
                if slow_in_ms.is_none_or(|ms| io_local_hal::time::now_ms().saturating_sub(waited_from_ms) < ms) {
                    // Not the advertising's own time yet: the trial is seen to at the top.
                    continue;
                }
                if !bt.pace_advertising(true).await {
                    pace_refused = pace_refused.saturating_add(1);
                    // Not taken (a phone connecting just now, or the controller said no): again in 10 s.
                    quick_since_ms = Some(io_local_hal::time::now_ms().saturating_sub(QUICK_ADVERTISING_MS - 10_000));
                }
                continue;
            }
        };
        match woke {
            Either::First(io_local_bt::LinkWake::Work) => {
                // bulk: dashboard traffic first, then a few notifications of bulk data.
                while let Ok(out_msg) = BLE_OUTBOUND_CH.try_receive() {
                    send_ble_outbound(&mut bt, out_msg).await;
                }
                bt.pump_link_work().await;
            }
            Either::First(io_local_bt::LinkWake::Packet(pkt)) => {
                // Looked at before: a lost link has the controller told to stay awake at once.
                care.before_packet(&bt);
                if let Some(ev) = bt.handle_rx_packet(pkt, &mut diag).await {
                    care.event(&ev);
                    hang_up_before_restart(&mut bt, &ev).await;
                    handle_ble_app_event(ev, &mut diag).await;
                }
                while let Some(ev) = bt.pop_pending_event() {
                    care.event(&ev);
                    hang_up_before_restart(&mut bt, &ev).await;
                    handle_ble_app_event(ev, &mut diag).await;
                }
                // Lens says which apps' notifications to show; any at all means pairing with
                // the phone, which is where they come from.
                let wanted = io_local_app_dashboard::board().wants_notifications();
                if wanted != phone_notifications {
                    phone_notifications = wanted;
                    bt.set_phone_notifications(wanted).await;
                    if !wanted {
                        io_local_app_dashboard::from_phone(io_local_app_dashboard::FromPhone::Lost);
                    }
                }
                // What plays is asked for only while a dashboard shows it, and only one that is
                // in use, not one being looked at, has the phone pair for it.
                let (music, kept) = io_local_app_dashboard::made::wants_music();
                bt.set_now_playing(music, kept).await;
                let notify_now = bt.is_notifications_enabled();
                if notify_now && !prev_notify_enabled {
                    // Push fresh GlassesStatus once CCCD notifications are actually subscribed.
                    post_os_event(OsEvent::BleConnected(true));
                }
                prev_notify_enabled = notify_now;
                sync_bt_diag_state(&bt);
            }
            Either::Second(out_msg) => {
                send_ble_outbound(&mut bt, out_msg).await;
            }
        }
    }
}

// ============================================================================
// Task 3: 200 Hz 6-Axis IMU, SpatialStabilizer & Unified GestureEngine
// ============================================================================
#[inline]
fn imu_wake_mode_from_u8(v: u8) -> ImuWakeMode {
    match v {
        0 => ImuWakeMode::Off,
        2 => ImuWakeMode::HeadDown,
        _ => ImuWakeMode::HeadUp,
    }
}

#[inline]
fn wrap_delta_deg(a: f32, b: f32) -> f32 {
    let mut d = a - b;
    while d >= 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    d
}

fn build_gesture_config(wake_mode_u8: u8, wake_angle_u8: u8, tap_sens_u8: u8) -> GestureConfig {
    let (tap_g, tap_jerk) = match tap_sens_u8 {
        0 => (1.05, 125.0), // Low (anti-false-trigger)
        2 => (0.52, 65.0),  // High (sensitive)
        _ => (0.75, 90.0),  // Medium (default)
    };
    GestureConfig {
        wake_mode: imu_wake_mode_from_u8(wake_mode_u8),
        wake_angle_deg: (wake_angle_u8.clamp(0, 60)) as f32,
        tap_threshold_g: tap_g,
        tap_jerk_threshold_g_per_s: tap_jerk,
        ..GestureConfig::default()
    }
}

#[embassy_executor::task]
async fn imu_task() {
    Timer::after(Duration::from_millis(1_000)).await;
    io_local_boot::watchdog_feed();

    let imu = ImuDriver::probe_or_simulated(I2cBus::Bus1, SimMotionProfile::Stationary);
    IMU_WHO_AM_I.store(imu.who_am_i(), Ordering::Relaxed);
    io_local_boot::set_boot_stage(40);
    log_println!(
        "[IMU] active kind={} who_am_i=0x{:02X} hw_tap={}",
        imu.kind().as_str(),
        imu.who_am_i(),
        imu.hw_tap_enabled()
    );

    // A look for a compass, once, now that the motion sensor has been found and nothing is being
    // asked of it: reads only, on the motion sensor's bus only (see `mag_probe`). Each read takes
    // the bus for itself, names its own address and lets go, so the motion sensor's driver is
    // left as it was; a chip that is not there costs about 12 ms a try, two tries at most.
    //
    // If it is the compass that answered, it is started here, once (`compass.rs`): three writes
    // and a 20 ms wait. After that it is only spoken to while the display is on.
    let mut compass = {
        use io_local_imu::mag_probe::{MAG_ADDR_MMC5603NJ, MAG_PROBE_BUS, MagProbe};
        let bus = io_local_hal::i2c::BesI2c::new(MAG_PROBE_BUS);
        let found = MagProbe::look(|reg| bus.read_reg(MAG_ADDR_MMC5603NJ, reg));
        power_log::sensors_found(imu.kind(), imu.who_am_i(), found);
        power_log::say_sensors();
        compass::Compass::start(found).await
    };

    let mut stabilizer = if imu.kind() == ImuKind::Simulated {
        log_println!("[IMU] mount=identity (simulated)");
        SpatialStabilizer::default()
    } else {
        let (euler, from_factory) = MountMatrix::read_factory_euler_deg();
        log_println!(
            "[IMU] mount=({},{},{}) factory={}",
            Places(euler[0], 2),
            Places(euler[1], 2),
            Places(euler[2], 2),
            from_factory
        );
        let mut stabilizer = SpatialStabilizer::new(
            StabilizerConfig::default()
                .with_mount_matrix(MountMatrix::from_euler_deg(euler[0], euler[1], euler[2])),
        );
        if let Some(zero) = io_local_imu::calibration::read_factory_gyro_bias_dps() {
            stabilizer.seed_gyro_bias(zero);
            log_println!("[IMU] factory gyroscope zero ({},{},{}) dps", Places(zero[0], 2), Places(zero[1], 2), Places(zero[2], 2));
        }
        stabilizer
    };

    let mut synced_wake = WAKE_MODE_ATOMIC.load(Ordering::Relaxed);
    let mut synced_angle = WAKE_ANGLE_ATOMIC.load(Ordering::Relaxed);
    let mut synced_tap = TAP_SENS_ATOMIC.load(Ordering::Relaxed);
    let mut gestures =
        GestureEngine::new(build_gesture_config(synced_wake, synced_angle, synced_tap));
    if imu.hw_tap_enabled() {
        gestures.set_tap_enabled(false);
        let _ = imu.set_tap_sensitivity(synced_tap);
    }

    let mut hw_tap_debouncer = HardwareTapDebouncer::new(gestures.config().tap_cooldown_us);
    let mut last_sample_us = io_local_hal::time::now_us();
    let mut last_motion_post_us = last_sample_us;
    let mut motion_active_until_us = last_sample_us;
    let mut last_diag_us = last_sample_us;
    let mut prev_yaw: f32 = 0.0;
    let mut prev_pitch: f32 = 0.0;
    let mut prev_roll: f32 = 0.0;
    // power: with the display asleep only the head coming up is looked for, and the
    // accelerometer can tell that alone. The gyroscope, most of the sensor's current, is off
    // until the display is on again. `false` once a sensor has said it cannot do this.
    let mut gyro_can_rest = true;
    let mut gyro_on = true;
    let mut sensor_asleep = false;
    // The ST sensor, just woken from the folded rest: its taps are not believed before this.
    let mut hw_tap_ignored_until_us: u64 = 0;
    // A wake that would not go is said once, not every time it is tried again.
    let mut wake_failure_said = false;
    // rest: whether the glasses, open, lie as still as only a table holds them.
    let mut stillness = io_local_imu::stillness::Stillness::new();
    let mut stillness_said_ms = io_local_hal::time::now_ms() as u32;

    loop {
        // rest: lying still, the accelerometer alone is read twice a second, and the first
        // reading that says the glasses were moved brings everything back.
        if rest::resting_still() {
            if gyro_on && gyro_can_rest && imu.set_power(io_local_imu::ImuPower::AccelOnly) == Ok(true) {
                gyro_on = false;
            }
            if let Ok(raw) = imu.read_accel() {
                if let Some(mg) = stillness.moved(raw.accel_vec()) {
                    stillness.reset();
                    rest::moved(io_local_hal::time::now_ms() as u32, mg as u32);
                    continue;
                }
            }
            Timer::after(Duration::from_millis(500)).await;
            continue;
        }
        // rest: folded and resting, the whole sensor sleeps until the glasses are opened.
        if rest::resting() {
            stillness.reset();
            let told = imu.set_power(io_local_imu::ImuPower::Asleep);
            log_println!("[IMU] asleep while the glasses rest: {:?}", told);
            // Only the hinge ends this rest (`rest::step`, from the sensors task), and it does
            // not need the motion sensor: nothing reads it until this returns.
            power_log::motion_sensor(if told == Ok(true) { 1 } else { 2 });
            rest::motion_woken().await;
            gyro_on = false;
            sensor_asleep = true;
            wake_failure_said = false;
        }
        let display_on = SCREEN_ACTIVE_ATOMIC.load(Ordering::Relaxed);
        if !gyro_on && (display_on || !gyro_can_rest || sensor_asleep) {
            // Tried again each time round until the sensor has taken it.
            let told = imu.set_power(io_local_imu::ImuPower::Full);
            if sensor_asleep && (told.is_ok() || !wake_failure_said) {
                log_println!("[IMU] awake again after rest: {:?}", told);
                wake_failure_said = told.is_err();
            }
            if told.is_ok() {
                gyro_on = true;
                sensor_asleep = false;
                power_log::motion_sensor(0);
                if imu.kind() == ImuKind::Lsm6dsr {
                    // The ST sensor's gyroscope starts from power-down, which takes longer; and
                    // its accelerometer starting up can look like a tap to its own detector, so
                    // what that holds is read once and thrown away, and taps are not believed
                    // until a little after.
                    Timer::after(Duration::from_millis(io_local_imu::driver::LSM_WAKE_SETTLE_MS as u64)).await;
                    let _ = imu.poll_hardware_tap();
                    hw_tap_ignored_until_us = io_local_hal::time::now_us() + 20_000;
                } else {
                    // The gyroscope needs 35 ms before what it says is true.
                    Timer::after(Duration::from_millis(40)).await;
                }
                last_sample_us = io_local_hal::time::now_us();
            }
        } else if gyro_on && gyro_can_rest && !display_on {
            match imu.set_power(io_local_imu::ImuPower::AccelOnly) {
                Ok(true) => gyro_on = false,
                Ok(false) => gyro_can_rest = false,
                Err(_) => {}
            }
        }

        // Dynamically synchronize GestureEngine thresholds from live OS setting atomics.
        let wm = WAKE_MODE_ATOMIC.load(Ordering::Relaxed);
        let wa = WAKE_ANGLE_ATOMIC.load(Ordering::Relaxed);
        let ts = TAP_SENS_ATOMIC.load(Ordering::Relaxed);
        if wm != synced_wake || wa != synced_angle || ts != synced_tap {
            let tap_changed = ts != synced_tap;
            synced_wake = wm;
            synced_angle = wa;
            synced_tap = ts;
            gestures.set_config(build_gesture_config(wm, wa, ts));
            if tap_changed && imu.hw_tap_enabled() {
                let _ = imu.set_tap_sensitivity(ts);
            }
        }

        let now_us = io_local_hal::time::now_us();
        if let Some(tap) = imu.poll_hardware_tap().filter(|_| now_us >= hw_tap_ignored_until_us) {
            if hw_tap_debouncer.accept(now_us) {
                log_println!(
                    "[IMU] hw_tap: count={} axis={} dir={}",
                    tap.count,
                    tap.axis_str(),
                    tap.sign_char()
                );
                post_os_event(OsEvent::TempleTap);
            } else {
                log_println!(
                    "[IMU] hw_tap suppressed (debounce): count={} axis={} dir={}",
                    tap.count,
                    tap.axis_str(),
                    tap.sign_char()
                );
                if hw_tap_debouncer.is_second(now_us) {
                    post_os_event(OsEvent::TempleTapAgain);
                }
            }
        }

        let dt_s = ((now_us.wrapping_sub(last_sample_us) as f32) * 1e-6).clamp(0.001, 0.05);
        last_sample_us = now_us;

        if let Ok(raw) = if gyro_on { imu.read_sample() } else { imu.read_accel() } {
            compass.gravity(raw.accel_vec());
            // rest: open, the display off, nothing being received, and still for ten minutes:
            // they have been put down. With the display on someone is looking at it.
            let now_ms = (now_us / 1000) as u32;
            if display_on || FAST_OTA_ACTIVE.load(Ordering::Relaxed) || imu.kind() == ImuKind::Simulated {
                stillness.reset();
            } else {
                stillness.feed(raw.accel_vec(), now_ms);
                if stillness.should_rest(now_ms) {
                    rest::still(now_ms, stillness.still_ms(now_ms) / 1000);
                    continue;
                }
            }
            if now_ms.wrapping_sub(stillness_said_ms) >= 600_000 {
                // How still they were, so that the limits can be checked against this sensor.
                stillness_said_ms = now_ms;
                let seen = stillness.take_seen(now_ms);
                if seen.quietest_tenths != u16::MAX {
                    log_println!(
                        "[PWR] stillness in ten minutes: longest {} s, ended {} times by a shake and {} by a lean; quietest second ranged {} mg",
                        seen.longest_s,
                        seen.shaken,
                        seen.drifted,
                        power_log::Tenths(seen.quietest_tenths as i32)
                    );
                }
            }
            let att = if gyro_on { stabilizer.update(raw, dt_s).0 } else { stabilizer.update_accel_only(raw, dt_s) };
            let body = stabilizer.last_body_sample();

            // power: without the gyroscope only the wake is to be believed.
            if let Some(gev) = gestures.update_with_dt(att, &body, dt_s).filter(|gev| gyro_on || *gev == GestureEvent::Wake) {
                match gev {
                    GestureEvent::Wake => {
                        log_println!("[IMU] gesture: Wake");
                        post_os_event(OsEvent::WakeGesture);
                    }
                    GestureEvent::ShakeSleep => {
                        log_println!("[IMU] gesture: ShakeSleep");
                        post_os_event(OsEvent::ShakeSleep);
                    }
                    GestureEvent::NodConfirm => {
                        log_println!("[IMU] gesture: NodConfirm");
                        post_os_event(OsEvent::NodConfirm);
                    }
                    GestureEvent::TempleTap => {
                        log_println!("[IMU] gesture: TempleTap");
                        post_os_event(OsEvent::TempleTap);
                    }
                }
            }

            // (which asks for nothing with the display off)
            if gyro_on {
                hosted_head::read(now_ms, att.pitch_deg, att.roll_deg, body.accel_vec(), body.gyro_vec());
            }

            // Emit ImuMotion ONLY when the active app needs it, using a hysteretic
            // angular threshold (0.25 deg to wake from idle stillness, 0.08 deg while moving) so
            // stationary MEMS micro-noise never defeats zero-redraw power saving.
            if IMU_NEED_MOTION_ATOMIC.load(Ordering::Relaxed)
                && now_us.wrapping_sub(last_motion_post_us) >= 15_000
            {
                let dyaw = fabsf(wrap_delta_deg(att.yaw_deg, prev_yaw));
                let dpitch = fabsf(att.pitch_deg - prev_pitch);
                let droll = fabsf(wrap_delta_deg(att.roll_deg, prev_roll));
                let is_tracking = now_us.wrapping_sub(motion_active_until_us) > (u64::MAX / 2)
                    || now_us <= motion_active_until_us;
                let thresh_deg = if is_tracking { 0.08 } else { 0.25 };
                if dyaw >= thresh_deg || dpitch >= thresh_deg || droll >= thresh_deg {
                    let motion_dt_s = ((now_us.wrapping_sub(last_motion_post_us) as f32) * 1e-6)
                        .clamp(0.005, 0.1);
                    prev_yaw = att.yaw_deg;
                    prev_pitch = att.pitch_deg;
                    prev_roll = att.roll_deg;
                    last_motion_post_us = now_us;
                    motion_active_until_us = now_us.wrapping_add(350_000);
                    post_os_event(OsEvent::ImuMotion {
                        yaw_deg: att.yaw_deg,
                        pitch_deg: att.pitch_deg,
                        roll_deg: att.roll_deg,
                        yaw_rate_dps: body.gz_dps,
                        pitch_rate_dps: body.gx_dps,
                        dt_s: motion_dt_s,
                    });
                }
            }

            // Keep diagnostics snapshot fresh at ~10 Hz without lock churn.
            if now_us.wrapping_sub(last_diag_us) >= 100_000 {
                last_diag_us = now_us;
                HEAD_NOW.store((now_us / 100_000) as u32 & 0xFFFF | ((att.pitch_deg * 10.0) as i16 as u16 as u32) << 16, Ordering::Relaxed);
                update_diag(|s| {
                    s.imu_pitch_deg = att.pitch_deg;
                    s.imu_roll_deg = att.roll_deg;
                    s.imu_yaw_deg = att.yaw_deg;
                });
            }
        }

        // 200 Hz (5 ms) when active (tap + spatial tracking); 40 Hz (25 ms) while asleep with
        // pitch-wake enabled (saves 80% I2C1/CPU wakeups); 20 Hz (50 ms) when temples folded or
        // asleep with pitch-wake disabled.
        let temple_open = TEMPLE_OPEN_ATOMIC.load(Ordering::Relaxed);
        let screen_active = SCREEN_ACTIVE_ATOMIC.load(Ordering::Relaxed);
        let wake_enabled = synced_wake != 0;
        let poll_ms = if temple_open && screen_active {
            5
        } else if temple_open && wake_enabled && gyro_on {
            25
        } else {
            // power: also with the gyroscope off, where the tilt is filtered over a quarter of
            // a second and twenty looks a second lose nothing.
            50
        };
        // The compass: a reading a second, here where the motion sensor is not being read, and
        // only with the display on and the glasses open. Otherwise it is not spoken to at all.
        // While a set-up asked from the phone is in progress it is read with the display asleep too.
        if ((temple_open && screen_active) || compass::setup_active()) && !FAST_OTA_ACTIVE.load(Ordering::Relaxed) {
            compass.step(io_local_hal::time::now_ms() as u32).await;
        }
        Timer::after(Duration::from_millis(poll_ms)).await;
    }
}

// ============================================================================
// Task 4: Optical Crown, Button/Long-Press Hold, Hall, Dual Batteries & RTC
// ============================================================================
/// The lower of the two batteries' voltages in millivolts, as last read; 0 before the first reading.
static LOW_BATTERY_MV: AtomicU32 = AtomicU32::new(0);

/// Answers the charging cable and the charging case.
///
/// Either takes its power away for about a second and a half and, over the same contacts,
/// asks: the cable what voltage to supply, the case how the glasses are
/// (`io_local_sensors::clip`). Nothing is ever sent but the answer to such a question. Two pins switch the contacts: 0x23 is
/// low for "charge" and high for "communicate", 0x22 is high to send and low to receive. Pin
/// 0x54 is low while power is there. The order and the waits are the stock firmware's.
#[embassy_executor::task]
async fn clip_task() {
    use io_local_hal::{gpio, uart2};
    use io_local_sensors::clip;

    const POWER_PIN: u8 = 0x54;
    const SEND_PIN: u8 = 0x22;
    const TALK_PIN: u8 = 0x23;
    let charge = || {
        gpio::write_pin(TALK_PIN, false);
        gpio::write_pin(SEND_PIN, true);
    };
    gpio::set_output(TALK_PIN, false);
    gpio::set_output(SEND_PIN, true);
    log_println!("[CLIP] contacts set to charge");
    Timer::after(Duration::from_millis(2_500)).await;

    let mut port_open = false;
    let mut asked: u32 = 0;
    let mut unanswered: u32 = 0;
    let mut case_line = clip::Seldom::new();
    let mut quiet_line = clip::Seldom::new();
    loop {
        if !gpio::read_pin(POWER_PIN) {
            // On power: have the port ready, and watch closely for the power going away.
            if !port_open {
                uart2::open();
                port_open = true;
                charge_feed::power_came();
                log_println!("[CLIP] power is there; listening for the cable");
            }
            Timer::after(Duration::from_millis(2)).await;
            continue;
        }
        if !port_open {
            // rest: folded, power arriving is noticed within a second rather than a quarter.
            Timer::after(Duration::from_millis(if rest::resting() { 1_000 } else { 250 })).await;
            continue;
        }

        // The power has just gone: listen for the cable's question for as long as stock does.
        uart2::flush();
        gpio::write_pin(SEND_PIN, false);
        gpio::write_pin(TALK_PIN, true);
        let began = io_local_hal::time::now_ms();
        let mut received = clip::Window::new();
        let mut question = None;
        while io_local_hal::time::now_ms().saturating_sub(began) < 1_100 {
            let mut more = false;
            while let Some(byte) = uart2::read() {
                received.push(byte);
                more = true;
            }
            if more {
                question = received.heard();
            }
            if question.is_some() {
                break;
            }
            Timer::after(Duration::from_millis(1)).await;
        }

        // The contacts turned to send, the answer, and back to charge: stock's order and waits.
        let send = async |frame: &[u8]| {
            Timer::after(Duration::from_millis(50)).await;
            gpio::write_pin(SEND_PIN, true);
            Timer::after(Duration::from_millis(20)).await;
            uart2::write(frame);
            for _ in 0..20 {
                if uart2::sent() {
                    break;
                }
                Timer::after(Duration::from_millis(1)).await;
            }
            Timer::after(Duration::from_millis(40)).await;
            charge();
        };
        match question {
            Some(clip::Heard::Cable(q)) => {
                let low = LOW_BATTERY_MV.load(Ordering::Relaxed);
                let (mv, wait_s) = clip::answer_for(if low == 0 { None } else { Some(low.min(u16::MAX as u32) as u16) });
                let frame = clip::answer(mv, wait_s);
                send(&frame).await;
                asked = asked.wrapping_add(1);
                log_println!(
                    "[CLIP] cable {} asked ({}-{}mV {}-{}mA, check {:02X} {}) after {}ms; answered {}mV 1000mA, ask again in {}s (answer {})",
                    q.hw_id, q.min_mv, q.max_mv, q.min_ma, q.max_ma, q.check, if q.checked { "ok" } else { "NOT matched" },
                    io_local_hal::time::now_ms().saturating_sub(began),
                    mv, wait_s, asked
                );
            }
            Some(clip::Heard::Case(q)) => {
                let st = snapshot_diag();
                let percent = st.min_battery_pct().unwrap_or(0);
                let told = clip::Told {
                    percent,
                    charging: percent < 100 && !charge_feed::both_held(),
                    advertising: st.ble_status == "ADV",
                    mv: LOW_BATTERY_MV.load(Ordering::Relaxed).min(u16::MAX as u32) as u16,
                };
                if let Some(frame) = clip::case_answer(q.command, &told) {
                    send(&frame).await;
                    if let Some(left_out) = case_line.say(q.command, io_local_hal::time::now_ms()) {
                        log_println!(
                            "[CASE] asked {} (its battery {}%, adapter {}); answered {}% {}mV ({} not logged)",
                            q.command, q.percent, q.adapter as u8, told.percent, told.mv, left_out
                        );
                    }
                } else {
                    charge();
                }
            }
            other => {
                charge();
                unanswered = unanswered.wrapping_add(1);
                let command = if let Some(clip::Heard::Other(command)) = other { command } else { 0 };
                if let Some(left_out) = quiet_line.say(command, io_local_hal::time::now_ms()) {
                    log_println!(
                        "[CLIP] no question to answer: {} bytes, command {:02X}, first {:02X?} (time {}, {} not logged)",
                        received.total, command, received.first, unanswered, left_out
                    );
                }
            }
        }

        // The power should come back. If it has not within a second and a half, the cable is out.
        let waited = io_local_hal::time::now_ms();
        while gpio::read_pin(POWER_PIN) && io_local_hal::time::now_ms().saturating_sub(waited) < 1_500 {
            Timer::after(Duration::from_millis(5)).await;
        }
        if gpio::read_pin(POWER_PIN) {
            uart2::close();
            port_open = false;
            log_println!("[CLIP] the cable is out");
        } else {
            charge_feed::power_came();
        }
    }
}

/// The microphone, which is opened only while the phone wants listening (`mic_live`,
/// `mic_capture`).
///
/// At the start it does two things that touch no microphone: half a minute in it logs two facts
/// for other work (how fast the processor runs, what the font takes), and it reads the note an
/// open microphone leaves where a reset cannot lose it. A microphone that was cut short by a
/// reset in its first minute, twice in a row, is not opened again, and what it had changed
/// (its supply and pads: the PMU keeps its registers through a reset) is put back, but like
/// every other change only once io-local has asked to be started again
/// (`mic_capture::CHANGE_AFTER_MS`).
///
/// What a reset while the microphone is open leads to: a hang with the processor stuck (a bus that never
/// answers, interrupts held off) ends in the hardware watchdog and io-local again; a fault, a
/// panic, or eight seconds without the watchdog task getting its turn goes through the crash
/// handler, which spends the latch, and ends in stock.
#[embassy_executor::task]
async fn mic_probe_task() {
    use io_local_hal::probe;

    Timer::after(Duration::from_secs(30)).await;
    let clock = mic_clip::core_clock();
    let font = store_backup::font();
    log_println!(
        "[MIC] core clock {} Hz: cycle counter over {} ticks of the 6 MHz counter (20 ms); slow counter moved {}",
        clock.0.unwrap_or(0),
        clock.1,
        clock.2
    );
    log_println!(
        "[MIC] font {} bytes, {}",
        font.0,
        if font.0 == 0 { "none loaded (built-in letters)" } else if font.1 { "copied into PSRAM" } else { "read from NAND as used" }
    );

    // A reset while the microphone was being opened, or in its first minute, may have been the
    // microphone's doing: it is not opened again. One after it had run for a minute is not.
    // Either way what was changed is put back.
    // Once is forgiven (resets have other causes); twice in a row is not.
    let found = probe::marker_read();
    let cut_short = matches!(found, probe::MARKER_CAPTURING | probe::MARKER_CAPTURE_BLOCKED);
    let mut blocked = found == probe::MARKER_CAPTURE_BLOCKED;
    // With the bone-conduction pickup open as well it is put down to that, not to the microphone.
    let pickup = (cut_short || found == probe::MARKER_STEADY) && mic_capture::pickup_was_open();
    let after = io_local_hal::mic_wearer::after_reset(cut_short, pickup, probe::pickup_resets_read());
    if found == probe::MARKER_CAPTURING && !after.counts_for_left {
        probe::marker_write(probe::MARKER_FINISHED);
    } else if found == probe::MARKER_CAPTURING {
        let times = probe::cut_count_read().saturating_add(1);
        probe::cut_count_write(times);
        blocked = times >= 2;
        log_println!("[MIC] the microphone was cut short by a reset in its first minute ({} in a row)", times);
        probe::marker_write(if blocked { probe::MARKER_CAPTURE_BLOCKED } else { probe::MARKER_FINISHED });
    }
    if pickup {
        wearer::after_reset(after);
    }
    if mic_capture::blocks_were_on() {
        mic_blocks::cut_short(cut_short);
    }
    if blocked {
        log_println!("[MIC] the microphone is not opened while the note about that lasts (it is in memory a reset keeps)");
    }
    if cut_short || found == probe::MARKER_STEADY {
        if found == probe::MARKER_STEADY {
            probe::marker_write(probe::MARKER_FINISHED);
            log_println!("[MIC] a reset came while the microphone was open and steady: what it had changed is put back");
        }
        if mic_capture::recovery_due() {
            while io_local_boot::guard::trial_elapsed_ms() < mic_capture::CHANGE_AFTER_MS {
                Timer::after(Duration::from_secs(1)).await;
            }
            if io_local_boot::boot_latch_armed() != Some(false) {
                mic_capture::recover().await;
            } else {
                log_println!("[MIC] cap recover: left for the next start, io-local has not asked to be started again");
            }
        }
    }
    mic_capture::ready(blocked);

    let mut report = mic_capture::Report::new();
    loop {
        if rest::resting() {
            // rest: folded, there is nothing to start. Opening the glasses ends the wait at once.
            let _ = select(rest::microphone_woken(), Timer::after(Duration::from_secs(2))).await;
        } else {
            Timer::after(Duration::from_millis(200)).await;
        }
        // Blocks finished before listening stopped still go to a phone that is sent them.
        mic_live::push_step();
        if !battery_care::microphone_off() && mic_live::should_run(FAST_OTA_ACTIVE.load(Ordering::Relaxed)) {
            // Listening: until the phone says stop or an update begins. Then on round the
            // loop, where listening is taken up again. The blocks go into the update staging
            // buffer, idle unless an update is being received.
            recording_light(true);
            mic_live::run(
                &mut report,
                staging(),
                || {
                    !mic_live::wanted()
                        || rest::resting()
                        || battery_care::microphone_off()
                        || FAST_OTA_ACTIVE.load(Ordering::Relaxed)
                },
                |head| post_ble_outbound(BleOutbound::AudioReady { head }),
            )
            .await;
            recording_light(false);
        }
    }
}

/// Whether the microphone is open (listening): the white light is then lit, as
/// stock lights it while it records, so that people nearby can see it.
static MICROPHONE_OPEN: AtomicBool = AtomicBool::new(false);

/// The microphone task says when it opens and closes the microphone. The sensors task, which
/// has the light, is woken to show it at once.
fn recording_light(open: bool) {
    MICROPHONE_OPEN.store(open, Ordering::Relaxed);
    rest::nudge();
}

#[embassy_executor::task]
async fn sensors_task() {
    Timer::after(Duration::from_millis(1_600)).await;
    io_local_boot::watchdog_feed();

    let mut hub = SensorHub::init_all();
    io_local_boot::watchdog_feed();
    charge_feed::poke();
    let _ = hub.set_status_led_rgb(29, 17, 0);

    let telem = hub.read_telemetry();
    // Shut down AW21104 charge pump (`GCR.CHIPEN = 0`) right after the brief boot glow to save mW.
    let _ = hub.set_status_led_rgb(0, 0, 0);
    io_local_boot::set_boot_stage(50);

    let crown_id = telem.crown_ids.map(|c| c.2 as u32).unwrap_or(0);
    let crown_bus_tag: u32 = match hub.crown().map(|c| c.bus()) {
        Some(I2cBus::Bus0) => 0x10,
        Some(I2cBus::Bus1) => 0x20,
        Some(_) => 0x30,
        None => 0x00,
    };
    let pmu_id1 = io_local_sensors::read_pmu_ids()
        .map(|(_, id1)| id1 as u32)
        .unwrap_or(0);
    let imu_id = IMU_WHO_AM_I.load(Ordering::Relaxed) as u32;
    io_local_boot::record_flight_slot(
        0xE0,
        0x5334_304F, // "S40O"
        (crown_bus_tag << 24)
            | (crown_id << 16)
            | ((telem.batteries.left.soc_pct as u32) << 8)
            | (telem.batteries.right.soc_pct as u32),
        (pmu_id1 << 16) | (imu_id << 8) | (if telem.temple_folded { 1 } else { 0 }),
        telem.batteries.min_voltage_mv() as u32,
    );
    log_println!(
        "[SENSORS] crown={:?} bus={:?} pmu_id1=0x{:04X} led={:?} batL={}%({}mV,{}C) batR={}%({}mV) temple_folded={} lux={}",
        telem.crown_ids,
        hub.crown().map(|c| c.bus()),
        pmu_id1,
        telem.led_id,
        telem.batteries.left.soc_pct,
        telem.batteries.left.voltage_mv,
        telem.batteries.left.temp_c,
        telem.batteries.right.soc_pct,
        telem.batteries.right.voltage_mv,
        telem.temple_folded,
        telem.ambient_lux
    );

    let mut last_bat_l = telem.batteries.left.soc_pct;
    let mut last_bat_r = telem.batteries.right.soc_pct;
    let mut last_temple_open = !telem.temple_folded;
    let mut dark = false;
    charge_feed::poke();
    // Battery care and the light sensor: what the chips hold is read and logged, nothing written.
    let mut care = battery_care::Care::start(&mut hub);
    care.step(&mut hub, !io_local_hal::gpio::read_pin(0x54), &telem.batteries, io_local_hal::time::now_ms());
    io_local_boot::watchdog_feed();
    let mut light = display_care::Light::start(&mut hub);
    let init_bat_valid = last_bat_l > 0 || last_bat_r > 0 || telem.batteries.min_voltage_mv() > 0;
    TEMPLE_OPEN_ATOMIC.store(last_temple_open, Ordering::Relaxed);
    update_diag(|s| {
        s.battery_left_pct = last_bat_l;
        s.battery_right_pct = last_bat_r;
        s.battery_mv = telem.batteries.min_voltage_mv();
        s.battery_valid = init_bat_valid;
        s.temple_open = last_temple_open;
        s.light_lux = telem.ambient_lux;
    });
    post_os_event(OsEvent::TelemetryUpdate {
        bat_l: last_bat_l,
        bat_r: last_bat_r,
        bat_mv: telem.batteries.min_voltage_mv(),
        lux: telem.ambient_lux,
        temple_open: last_temple_open,
    });

    // Live button hold state driving the smooth 0.85s Long-Press Exit Charge Ring.
    let mut press_start_ms: Option<u64> = None;
    let mut hold_active = false;
    // The crown was held as the temples opened, and has not been let go since: that chose the
    // built-in dashboard, and is no long press.
    let mut held_open = false;
    let mut last_hold_tick_ms: u64 = 0;
    let mut hold_suppressor = HoldClickSuppressor::default();
    let mut last_telem_ms = io_local_hal::time::now_ms();
    // How the charging goes is looked at every half second (`charge_feed` keeps it going).
    let mut last_look_ms: u64 = 0;
    let mut looks: u32 = 0;
    let mut charge_light = 0u8;
    // Whether the white recording light is what the light shows now.
    let mut recording_lit = false;
    let mut unplugged_checks = 0u8;
    let mut power_seen = false;
    let mut power_changes = 0u32;
    // The seconds left of the soonest timer, as the display was last told.
    let mut last_timer_s: Option<u32> = None;
    let mut keeper = clock::Keeper::new();
    // The light as an alarm or a timer blinks it now.
    let mut blinks: Option<bool> = None;
    // Once a minute: how much the processor slept and what the batteries give.
    let mut spent_ms = io_local_hal::time::now_ms();
    let mut spent_mark = power_log::mark();
    let mut clock_watch = pace::Watch::new();
    let mut folded_watch = deep::Watch::new();
    let mut held_look = held::Look::new();
    // power: how big the batteries are, said once, so that milliamps can be turned into hours.
    {
        let said = |side: &str, size: Option<(u32, u32)>| match size {
            Some((made, full)) => log_println!(
                "[PWR] {} battery: made to hold {} mAh, holds {} mAh when full by its gauge's reckoning",
                side,
                power_log::Tenths(made as i32),
                power_log::Tenths(full as i32)
            ),
            None => log_println!("[PWR] {} battery: its gauge did not say how big it is", side),
        };
        let [left, right] = hub.battery_sizes();
        said("left", left);
        said("right", right);
    }

    loop {
        held_look.step(&mut hub, last_temple_open && care.as_found());
        let now_ms = io_local_hal::time::now_ms();
        let pressed_now = is_button_pressed();

        if held_open && pressed_now {
        } else if pressed_now {
            match press_start_ms {
                None => {
                    press_start_ms = Some(now_ms);
                    last_hold_tick_ms = now_ms;
                    hold_suppressor.on_press_down(now_ms);
                }
                Some(start_ms) => {
                    if now_ms.saturating_sub(start_ms) >= HOLD_CHARGE_DELAY_MS {
                        if !hold_active {
                            hold_active = true;
                            hold_suppressor.mark_hold_engaged();
                            last_hold_tick_ms = now_ms;
                            post_os_event(OsEvent::CrownHoldUpdate {
                                holding: true,
                                dt_s: 0.025,
                            });
                        } else if now_ms.saturating_sub(last_hold_tick_ms) >= 20 {
                            let dt_s =
                                ((now_ms - last_hold_tick_ms) as f32 * 1e-3).clamp(0.01, 0.1);
                            last_hold_tick_ms = now_ms;
                            post_os_event(OsEvent::CrownHoldUpdate {
                                holding: true,
                                dt_s,
                            });
                        }
                    }
                }
            }
        } else {
            held_open = false;
            if hold_active {
                hold_active = false;
                post_os_event(OsEvent::CrownHoldUpdate {
                    holding: false,
                    dt_s: 0.0,
                });
            }
            if press_start_ms.take().is_some() {
                hold_suppressor.mark_release(now_ms);
            }
        }

        let screen_on = SCREEN_ACTIVE_ATOMIC.load(Ordering::Relaxed);
        let low_power = !screen_on || !last_temple_open;
        hub.set_low_power(low_power);
        // The "Crown" setting: noticed the next time round, half a second at most.
        let counts = io_local_sensors::detent_threshold_for(CROWN_LEVEL_ATOMIC.load(Ordering::Relaxed));
        if let Some(crown) = hub.crown_mut().filter(|crown| crown.detent_threshold() != counts) {
            crown.set_detent_threshold(counts);
        }
        // rest: folded for long enough, the glasses rest; opened, everything comes back at once.
        // Too hot or too cold, they rest as if folded.
        rest::step(!last_temple_open || battery_care::must_rest(), io_local_hal::time::now_ms() as u32);
        extra_memory::look();
        folded_watch.step(io_local_hal::time::now_ms() as u32, power_seen, FAST_OTA_ACTIVE.load(Ordering::Relaxed));
        clock_watch.step(io_local_hal::time::now_ms() as u32, screen_on, FAST_OTA_ACTIVE.load(Ordering::Relaxed));
        let resting = rest::resting();
        if resting {
            // Folded, the crown turns nothing: it is looked at as seldom as this task comes round.
            hub.set_poll_interval_ms(5_000);
        }

        // The clock, what is due by it, and the timers: a timer or an alarm that is over wakes
        // the display, or blinks the light while the glasses are folded.
        let can_be_seen = last_temple_open && !battery_care::must_rest() && !FAST_OTA_ACTIVE.load(Ordering::Relaxed);
        let clock_wait_ms = keeper.step(can_be_seen);
        // To-dos ticked off while the phone was away, now that it is back.
        if let Some(action) = io_local_app_dashboard::late_tick() {
            post_ble_outbound(BleOutbound::DashboardAction(action));
        }
        // A reply nothing was heard of: the wearer is told.
        show_card(io_local_app_dashboard::reply_overdue());
        todo_list::step();
        let timer_s = io_local_app_dashboard::board().timer(io_local_hal::time::now_ms() as u32).map(|timer| timer.0);
        if screen_on && timer_s != last_timer_s {
            post_os_event(OsEvent::TimerTick);
        }
        last_timer_s = timer_s;

        let wait_ms = if pressed_now || hold_active {
            20
        } else if power_seen || !low_power {
            // On power, for the light. The feeding has its own task.
            500
        } else if !resting {
            1_500
        } else {
            // rest: the hinge and the button wake this task by themselves.
            5_000
        };
        let wait_ms = wait_ms.min(io_local_app_dashboard::timer_wait_ms(screen_on) as u64).min(clock_wait_ms);

        match select(
            hub.wait_input_events(),
            // The rest beginning or ending, or the microphone opening or closing, ends the wait.
            select(Timer::after(Duration::from_millis(wait_ms)), rest::nudged()),
        )
        .await
        {
            Either::First(events) => {
                let ev_now_ms = io_local_hal::time::now_ms();
                for ev in events {
                    match ev {
                        InputEvent::CrownRotate(steps) => {
                            update_diag(|s| s.crown_pos = s.crown_pos.saturating_add(steps as i32));
                            post_os_event(OsEvent::CrownRotate(steps));
                        }
                        InputEvent::CrownTurnBegins => post_os_event(OsEvent::CrownTurnBegins),
                        InputEvent::ButtonPressDown => {
                            if press_start_ms.is_none() {
                                press_start_ms = Some(ev_now_ms);
                                last_hold_tick_ms = ev_now_ms;
                                hold_suppressor.on_press_down(ev_now_ms);
                            }
                        }
                        InputEvent::ButtonRelease => {
                            if hold_active {
                                hold_active = false;
                                post_os_event(OsEvent::CrownHoldUpdate {
                                    holding: false,
                                    dt_s: 0.0,
                                });
                            }
                            press_start_ms = None;
                            // Keep hold suppression armed across ButtonRelease until the
                            // deferred ButtonClick/ButtonDoubleClick window drains.
                            hold_suppressor.mark_release(ev_now_ms);
                        }
                        InputEvent::ButtonFirstClick => {
                            if !hold_suppressor.suppresses_first_click() {
                                PRESS_ENDED_US.store(clock_us_low().max(1), Ordering::Relaxed);
                                post_os_event(OsEvent::CrownFirstPress);
                            }
                        }
                        InputEvent::ButtonClick => {
                            if !hold_suppressor.take_suppressed_click() {
                                post_os_event(OsEvent::CrownPressSettled);
                            }
                        }
                        InputEvent::ButtonDoubleClick => {
                            if !hold_suppressor.take_suppressed_double_click() {
                                post_os_event(OsEvent::CrownDoubleClick);
                            }
                        }
                        InputEvent::ButtonLongPress => {
                            // Handled smoothly by live `CrownHoldUpdate` 0.85s Charge Ring;
                            // keep click suppression armed until release + double-click window.
                            hold_suppressor.mark_hold_engaged();
                        }
                        InputEvent::TempleOpened => {
                            log_println!("[INPUT] TempleOpened");
                            let was_folded = !last_temple_open;
                            last_temple_open = true;
                            TEMPLE_OPEN_ATOMIC.store(true, Ordering::Relaxed);
                            update_diag(|s| s.temple_open = true);
                            post_os_event(OsEvent::TempleFolded(false));
                            // Held down as they open: the built-in dashboard. After the shell knows
                            // they are open, so that what is said about it is seen.
                            if was_folded && (press_start_ms.take().is_some() || is_button_pressed()) {
                                (held_open, hold_active) = (true, held_while_opening(&mut hold_suppressor, hold_active));
                            }
                        }
                        InputEvent::TempleClosed => {
                            log_println!("[INPUT] TempleClosed");
                            last_temple_open = false;
                            TEMPLE_OPEN_ATOMIC.store(false, Ordering::Relaxed);
                            update_diag(|s| s.temple_open = false);
                            post_os_event(OsEvent::TempleFolded(true));
                        }
                    }
                }
            }
            Either::Second(_) => {}
        }

        let cur_ms = io_local_hal::time::now_ms();
        // Charging, as the stock firmware arranges it (read out of Strix OS 1.0.8.22):
        //  - the charging cable asks what to supply and is answered (`clip_task`);
        //  - each battery's MAX17335 stops charging unless it is told to carry on every half
        //    second (`charge_feed`).
        // What the chips and pins report is logged every 20 seconds, to see whether it works.
        // Every change of the power pin is logged with its time, to see whether power from the
        // cable comes and goes. Pin 0x54 is low while power is connected.
        let power_now = !io_local_hal::gpio::read_pin(0x54);
        if power_now != power_seen {
            power_seen = power_now;
            power_changes = power_changes.wrapping_add(1);
            if power_now {
                charge_feed::power_came();
            }
            log_println!(
                "[PWR] power {} at {}ms (change {})",
                if power_now { "connected" } else { "gone" },
                cur_ms,
                power_changes
            );
        }
        if !pressed_now
            && !hold_active
            // A timer may end a little early.
            && (last_look_ms == 0 || cur_ms.saturating_sub(last_look_ms) + 20 >= io_local_sensors::CHARGE_FEED_PERIOD_MS)
        {
            last_look_ms = cur_ms.max(1);
            if looks % 40 == 0 {
                let [left, right] = charge_feed::last();
                let (longest_ms, late) = charge_feed::gaps();
                log_println!(
                    "[PIN] p23={} p22={} p54={} bank1={:08X} bank2={:08X} fed L={} R={} longest gap {} ms, {} late",
                    io_local_hal::gpio::read_pin(0x23) as u8,
                    io_local_hal::gpio::read_pin(0x22) as u8,
                    io_local_hal::gpio::read_pin(0x54) as u8,
                    io_local_hal::gpio::read_bank_levels(1),
                    io_local_hal::gpio::read_bank_levels(2),
                    left,
                    right,
                    longest_ms,
                    late
                );
                let (l, r) = hub.charger_registers();
                for (side, v) in [("L", l), ("R", r)] {
                    log_println!(
                        "[CHG] {} st={:04X} comm={:04X} i={} prot={:04X} alrt={:04X} chg={:04X} ichg={:04X} vchg={:04X}",
                        side, v[0], v[1], v[2] as i16, v[3], v[4], v[5], v[6], v[7]
                    );
                    if v[3] & 0x0800 != 0 {
                        log_println!("[CHG] {} its chip has cut charging off for over voltage and must be told when that is over; this firmware does not", side);
                    }
                }
            }
            looks = looks.wrapping_add(1);

            // The light: amber while power is connected and a battery still has room, green once
            // both are full, off without power. Pin 0x54 is low while power is connected.
            // The light goes out only when power has been gone for three seconds, so the second
            // and a half the charging cable takes it away for does not make it blink.
            let plugged = power_now;
            unplugged_checks = if plugged { 0 } else { unplugged_checks.saturating_add(1) };
            let light = if !plugged && unplugged_checks < 6 {
                charge_light
            } else if !plugged || charge_feed::both_held() {
                // Nor while neither may be charged.
                0u8
            } else if looks % 10 != 1 && charge_light != 0 {
                charge_light
            } else {
                let (full_l, full_r) = hub.batteries_full();
                if (full_l || last_bat_l >= 99) && (full_r || last_bat_r >= 99) { 2 } else { 1 }
            };
            if light != charge_light {
                charge_light = light;
                if blinks.is_none() {
                    show_charge_light(&mut hub, light);
                }
                log_println!("[CHG] light: {}", ["off", "amber, charging", "green, full"][light as usize]);
            }
        }
        // An alarm that rings, or something over with the glasses folded, blinks amber, the
        // charging colour; the light then goes back to what it was saying.
        let blink = keeper.light();
        if blink != blinks {
            blinks = blink;
            match blink {
                Some(lit) => show_charge_light(&mut hub, lit as u8),
                None => show_charge_light(&mut hub, charge_light),
            }
            recording_lit = false;
        }
        // The recording light: white while the microphone is open, unless the light is saying
        // how the charging goes, which comes first. Dark, the light's chip is in standby.
        if charge_light != 0 || blinks.is_some() {
            recording_lit = false;
        } else {
            let open = io_local_sensors::led::RECORDING_WHITE != 0 && MICROPHONE_OPEN.load(Ordering::Relaxed);
            if open != recording_lit && hub.set_status_led_white(if open { io_local_sensors::led::RECORDING_WHITE } else { 0 }).is_ok() {
                recording_lit = open;
                log_println!("[MIC] recording light: {}", if open { "on" } else { "off" });
            }
        }
        let telem_period_ms = if !last_temple_open {
            30_000
        } else if !screen_on {
            15_000
        } else {
            1_000
        };
        // Something seen that wants seeing again: two more looks at most, two seconds apart.
        let telem_period_ms = if care.in_doubt() { telem_period_ms.min(2_000) } else { telem_period_ms };
        if !pressed_now && !hold_active && cur_ms.saturating_sub(spent_ms) >= 60_000 {
            let (left, right) = hub.battery_drain();
            power_log::say(cur_ms - spent_ms, spent_mark, left, right, power_seen);
            extra_memory::say_again();
            spent_ms = cur_ms;
            spent_mark = power_log::mark();
        }
        if !pressed_now && !hold_active && cur_ms.saturating_sub(last_telem_ms) >= telem_period_ms {
            last_telem_ms = cur_ms;
            let t = hub.read_telemetry();
            care.step(&mut hub, power_seen, &t.batteries, cur_ms);
            let bat_l = t.batteries.left.soc_pct;
            let bat_r = t.batteries.right.soc_pct;
            let bat_mv = t.batteries.min_voltage_mv();
            let temple_open = !t.temple_folded;

            let bat_valid = bat_l > 0 || bat_r > 0 || bat_mv > 0;
            TEMPLE_OPEN_ATOMIC.store(temple_open, Ordering::Relaxed);
            if bat_valid {
                LOW_BATTERY_MV.store(bat_mv as u32, Ordering::Relaxed);
            }
            update_diag(|s| {
                s.battery_left_pct = bat_l;
                s.battery_right_pct = bat_r;
                s.battery_mv = bat_mv;
                if bat_valid {
                    s.battery_valid = true;
                }
                s.temple_open = temple_open;
                s.light_lux = t.ambient_lux;
            });

            // Told as under or over the line, so that the two readings either side of it that
            // make the change are what the display hears whatever else is told in between.
            let is_dark = t.ambient_present && t.ambient_lux < if dark { 3 * DARK_LUX } else { DARK_LUX };
            let lux = if is_dark { t.ambient_lux.min(DARK_LUX - 1) } else { t.ambient_lux.max(DARK_LUX) };

            // Smooth zero-redraw ambient auto-brightness when a real W1160 lux sensor is online
            // and the waveguide display is active (never fires in Renode where ambient_present=false).
            let screen_on = SCREEN_ACTIVE_ATOMIC.load(Ordering::Relaxed);
            if let Some(level) = light.step(&hub, &t, screen_on, is_dark, cur_ms) {
                post_os_event(OsEvent::AmbientBrightness(level));
            }

            // Avoid waking display_ui_task while asleep unless temple state changed.
            let changed = is_dark != dark
                || bat_l != last_bat_l
                || bat_r != last_bat_r
                || temple_open != last_temple_open;
            if temple_open != last_temple_open || (screen_on && changed) {
                last_bat_l = bat_l;
                last_bat_r = bat_r;
                last_temple_open = temple_open;
                dark = is_dark;
                post_os_event(OsEvent::TelemetryUpdate {
                    bat_l,
                    bat_r,
                    bat_mv,
                    lux,
                    temple_open,
                });
            }
        }
    }
}

/// The light as the charging has it: 0 off, 1 amber, 2 green.
fn show_charge_light(hub: &mut SensorHub, light: u8) {
    let _ = match light {
        1 => hub.set_status_led_rgb(29, 17, 0),
        2 => hub.set_status_led_rgb(0, 17, 0),
        _ => hub.set_status_led_rgb(0, 0, 0),
    };
}

/// The temples open with the crown held: the built-in dashboard until the next start. A long
/// press that had begun ends, and letting go is no press. Returns that no hold is active.
fn held_while_opening(presses: &mut HoldClickSuppressor, hold_active: bool) -> bool {
    presses.mark_hold_engaged();
    if hold_active {
        post_os_event(OsEvent::CrownHoldUpdate { holding: false, dt_s: 0.0 });
    }
    dash::crown_held();
    false
}

// ============================================================================
// Task 5: IoLocalShell, 5 OS Apps, GC265 Backend & Dirty-Driven Power-Saving Loop
// ============================================================================
/// Apply an OS event to `IoLocalShell` and apps without touching `DisplayController`.
///
/// Returns `Some(hw_pwm)` when [`OsEvent::AmbientBrightness`] requests a panel brightness
/// register update so callers overlapping `scan_R` with next-frame preparation can apply it
/// safely after LCDC scanout completes.
fn apply_os_event_shell(
    ev: OsEvent,
    shell: &mut IoLocalShell,
    apps: &mut IoLocalAppSet,
) -> Option<u8> {
    shell.set_now_ms(io_local_hal::time::now_ms() as u32);
    clock::tell(shell);
    match ev {
        OsEvent::CrownRotate(steps) => shell.handle_input(ShellInput::CrownRotate(steps), apps),
        OsEvent::CrownTurnBegins => shell.handle_input(ShellInput::CrownTurnBegins, apps),
        OsEvent::CrownFirstPress => shell.handle_input(ShellInput::CrownFirstPress, apps),
        OsEvent::CrownPressSettled => shell.handle_input(ShellInput::CrownPressSettled, apps),
        OsEvent::CrownDoubleClick => shell.handle_input(ShellInput::CrownDoubleClick, apps),
        OsEvent::CrownHoldUpdate { holding, dt_s } => {
            shell.handle_input(ShellInput::CrownHoldProgress { holding, dt_s }, apps);
        }
        OsEvent::TempleFolded(folded) => {
            shell.handle_input(ShellInput::TempleFolded(folded), apps);
        }
        OsEvent::WakeGesture => shell.handle_input(ShellInput::WakeGesture, apps),
        OsEvent::ShakeSleep => shell.handle_input(ShellInput::ShakeSleep, apps),
        OsEvent::NodConfirm => shell.handle_input(ShellInput::NodConfirm, apps),
        OsEvent::GlanceUp => shell.handle_input(ShellInput::GlanceUp, apps),
        OsEvent::TempleTap => shell.handle_input(ShellInput::TempleTap, apps),
        OsEvent::TempleTapAgain => shell.handle_input(ShellInput::TempleTapAgain, apps),
        OsEvent::MarkTaken(at) => shell.mark_taken(at),
        OsEvent::ImuMotion {
            yaw_deg,
            pitch_deg,
            roll_deg,
            yaw_rate_dps,
            pitch_rate_dps,
            dt_s,
        } => {
            if yaw_deg.is_finite() {
                shell.system_mut().imu_yaw_x10 = (yaw_deg * 10.0).clamp(-3600.0, 3600.0) as i16;
            }
            if pitch_deg.is_finite() {
                shell.system_mut().imu_pitch_x10 = (pitch_deg * 10.0).clamp(-1800.0, 1800.0) as i16;
            }
            shell.handle_input(
                ShellInput::ImuMotion {
                    yaw_deg,
                    pitch_deg,
                    roll_deg,
                    yaw_rate_dps,
                    pitch_rate_dps,
                    dt_s,
                },
                apps,
            );
        }
        OsEvent::BleConnected(connected) => {
            shell.system_mut().ble_connected = connected;
            if connected {
                post_ble_outbound(BleOutbound::GlassesStatus(shell.glasses_status()));
            } else {
                io_local_app_dashboard::link_lost();
            }
        }
        OsEvent::SystemMsg(msg) => shell.on_system_message(msg, apps),
        OsEvent::NotifyMsg(msg) => {
            // For the rules about alerts. (The shell adds the teleprompter and the mirror itself.)
            shell.system_mut().doing = io_local_app_dashboard::doing(shell.system());
            shell.on_notify_message(msg);
        }
        OsEvent::AppMsg(payload) => shell.on_app_payload(&payload, apps),
        // It does not wake the display: only what is shown already is drawn again.
        OsEvent::NowPlaying => apps.music.now_playing(io_local_app_dashboard::playing(), io_local_hal::time::now_ms() as u32),
        OsEvent::TelemetryUpdate {
            bat_l,
            bat_r,
            bat_mv,
            lux,
            temple_open,
        } => {
            if bat_mv > 0 {
                update_diag(|s| s.battery_mv = bat_mv);
            }
            let prev_open = shell.system().temple_open;
            if temple_open != prev_open {
                shell.handle_input(ShellInput::TempleFolded(!temple_open), apps);
            }
            let sys = shell.system_mut();
            if bat_l > 0 {
                sys.battery_left_pct = bat_l;
            }
            if bat_r > 0 {
                sys.battery_right_pct = bat_r;
            }
            sys.ambient_lux = lux;
        }
        OsEvent::AmbientBrightness(hw_pwm) => {
            return Some(hw_pwm);
        }
        // Nothing to do but look again: the dashboard draws its countdown from the time, and
        // `clock::tell` has just said what rings.
        OsEvent::TimerTick => {}
        OsEvent::ShowHome { begins } => {
            if TEMPLE_OPEN_ATOMIC.load(Ordering::Relaxed) {
                shell.show_home(begins, apps);
            }
        }
    }
    None
}

fn apply_os_event(
    ev: OsEvent,
    shell: &mut IoLocalShell,
    apps: &mut IoLocalAppSet,
    display: &mut DisplayController,
) {
    if let Some(hw_pwm) = apply_os_event_shell(ev, shell, apps) {
        // Apply directly to IV654DSF reg 0x3E without mutating `shell.system().brightness`
        // so `DirtyTracker` never triggers GPU/framebuffer redraws on static scenes!
        if display_care::follows() && display.is_powered() {
            display.set_brightness(hw_pwm);
        }
    }
}

fn apply_hardware_setting(
    setting: HardwareSetting,
    display: &mut DisplayController,
) {
    match setting {
        HardwareSetting::Brightness(b) => {
            display_care::chosen(b);
            display.set_brightness(b);
        }
        HardwareSetting::DistancePreset(p) => {
            let preset = distance_preset_from_u8(p);
            display.set_distance(preset);
            update_diag(|s| s.distance_mode = preset);
        }
        HardwareSetting::WakeMode(mode) => {
            WAKE_MODE_ATOMIC.store(mode.to_u8(), Ordering::Relaxed);
        }
        HardwareSetting::WakeAngleDeg(angle) => {
            WAKE_ANGLE_ATOMIC.store(angle.clamp(0, 60), Ordering::Relaxed);
        }
        HardwareSetting::TapSensitivity(sens) => {
            TAP_SENS_ATOMIC.store(sens.min(2), Ordering::Relaxed);
        }
        HardwareSetting::CrownLevel(level) => {
            CROWN_LEVEL_ATOMIC.store(level.min(2), Ordering::Relaxed);
        }
        HardwareSetting::FactoryDepth(on) => {
            let measured = display.set_factory_depth(on);
            log_println!(
                "[DISP] factory depth {}: pictures moved by {:?}{}",
                if on { "on" } else { "off" },
                display.distances(),
                if measured { "" } else { " (this pair has no factory measure)" }
            );
        }
        // Up and down is done as the picture is packed (`render_left_eye_into_gray4`).
        HardwareSetting::Eyes(eyes) => {
            let (left, right) = eyes.sideways();
            display.set_eye_trim(left, right);
        }
        HardwareSetting::ParallaxPct(_) | HardwareSetting::LightHome(_) => {}
        HardwareSetting::All(all) => {
            if display_care::chosen_with(all.brightness, all.brightness_fixed) {
                display.set_brightness(all.brightness);
            }
            let preset = distance_preset_from_u8(all.distance_preset);
            display.set_distance(preset);
            update_diag(|s| s.distance_mode = preset);
            WAKE_MODE_ATOMIC.store(all.wake_mode.to_u8(), Ordering::Relaxed);
            WAKE_ANGLE_ATOMIC.store(all.wake_angle_deg.clamp(0, 60), Ordering::Relaxed);
            TAP_SENS_ATOMIC.store(all.tap_sensitivity.min(2), Ordering::Relaxed);
            let row = u16::from(all.picture_row.min(60));
            if display.row_window().0 != row {
                if display.is_powered() {
                    log_println!("[DISP] picture moved with the display on: first row {} -> {}", display.row_window().0, row);
                }
                let _ = display.set_vertical_offset(row);
            }
        }
    }
}

async fn dispatch_shell_outbound(
    shell: &mut IoLocalShell,
    display: &mut DisplayController,
) {
    for ev in shell.drain_outbound() {
        match ev {
            ShellOutbound::HandoffEndedByGlasses => {
                log_println!("[SHELL] handoff ended by glasses");
            }
            ShellOutbound::SendHosted(reply) => post_ble_outbound(BleOutbound::Hosted(reply)),
            ShellOutbound::SendPrompter(place) => post_ble_outbound(BleOutbound::PrompterWhere(place)),
            ShellOutbound::SendMusicControl(ctrl) => {
                post_ble_outbound(BleOutbound::MusicControl(ctrl));
            }
            ShellOutbound::SendDashboardAction(action) => {
                post_ble_outbound(BleOutbound::DashboardAction(action));
            }
            ShellOutbound::SendMark(mark) => post_ble_outbound(BleOutbound::Mark(mark)),
            ShellOutbound::SaveMarks => marks::changed(),
            ShellOutbound::PushGlassesStatus(st) => {
                post_ble_outbound(BleOutbound::GlassesStatus(st));
            }
            ShellOutbound::SyncSettings(sync) => {
                post_ble_outbound(BleOutbound::SettingsSync(sync));
            }
            ShellOutbound::AnswerAlarm { stop } => clock::answer(stop),
            ShellOutbound::TellAlertRules(rules) => post_ble_outbound(BleOutbound::AlertRules(rules)),
            ShellOutbound::PressNotification { uid, positive } => post_ble_outbound(BleOutbound::PressNotification { uid, positive }),
            // Which one it is, the dashboard keeps until the phone has answered.
            ShellOutbound::Reply { uid, .. } => post_ble_outbound(BleOutbound::Reply { uid }),
            ShellOutbound::KeepEyes(eyes) => saved::keep_eyes(eyes),
            ShellOutbound::TellOwnSettings(own) => post_ble_outbound(BleOutbound::OwnSettings(own)),
            ShellOutbound::ApplyHardwareSetting(setting) => {
                apply_hardware_setting(setting, display);
            }
            ShellOutbound::RequestStockRollback => {
                log_println!("[SHELL] Stock OS rollback confirmed -> resetting in 150ms");
                extra_memory::end_touch();
                Timer::after(Duration::from_millis(150)).await;
                io_local_boot::end_trial_and_rollback();
            }
        }
    }
}

/// Render a single stereoscopic eye into `gpu`'s command buffer using [`Gc265Backend`].
fn record_eye_commands(
    gpu: &mut Gpu25DCanvas,
    gfx: &mut GraphicsBuffers,
    font_ref: Option<&TtfFont>,
    font_data: Option<&FirmwareFontData>,
    shell: &mut IoLocalShell,
    apps: &mut IoLocalAppSet,
    eye_sign: f32,
) -> bool {
    gpu.begin_frame(0.0, 0.0);
    let gen_before = gfx.atlas.dirty_generation();
    dash::drawing();
    let had_overflow = gpu.record(|rec| {
        let mut backend = Gc265Backend::new(
            rec,
            gfx.atlas,
            gfx.atlas_bus_addr,
            gfx.radial_mask_src,
            gfx.edge_fade_src,
        )
        .with_icon_scratch(gfx.icon_scratch)
        .with_optional_font(font_ref, font_data);
        let mut painter = StereoPainter::new(&mut backend);
        shell.render_eye(&mut painter, eye_sign, apps);
        backend.had_overflow()
    });
    dash::drawn();
    if gfx.atlas.dirty_generation() != gen_before {
        // Ensure freshly rasterized DTCM A8 glyphs are globally visible on SysBus before GPU submit.
        cortex_m::asm::dsb();
    }
    had_overflow
}

/// Completed Left-eye GPU + Gray4 pack state ready to enter Phase A (`scan_L || render_R`).
struct PrebuiltLeftEye {
    stats: GpuFrameStats,
    overflow_l: bool,
    /// Letters newly drawn for it, the time they took, and what it is the first frame of.
    new_glyphs: u16,
    glyphs_us: u32,
    first: First,
}

/// Result of Phase A (`scan_L || render_R`), carrying the dirty row span for Phase B (`scan_R`).
struct LeftPresentRightRender {
    combined: GpuFrameStats,
    scan_l_us: u32,
    scan_y0: u16,
    scan_rows: u16,
    replayed: bool,
}

/// When the last press ended (the low 32 bits of the clock, in microseconds; 0: taken).
static PRESS_ENDED_US: AtomicU32 = AtomicU32::new(0);

fn clock_us_low() -> u32 {
    io_local_hal::time::now_us() as u32
}

/// `shell` has taken an event, or has been stepped: note what it began.
fn note_began(timing: &mut Timing, app_seen: &mut AppId, shell: &IoLocalShell) {
    let now_us = io_local_hal::time::now_us();
    if PRESS_ENDED_US.load(Ordering::Relaxed) != 0 {
        let ended = PRESS_ENDED_US.swap(0, Ordering::Relaxed);
        timing.began(Of::Press, now_us - (now_us as u32).wrapping_sub(ended) as u64);
    }
    if *app_seen != shell.active_app() {
        *app_seen = shell.active_app();
        timing.began(Of::Open, now_us);
    }
}

/// Pin the glyph atlas frame generation once for BOTH stereoscopic eyes, record the Left eye
/// (`+1.0`), submit to GC265 (yielding immediately to Embassy while GPU hardware runs), and pack
/// `L8 -> Gray4` into `fb_left`.
#[allow(clippy::too_many_arguments)]
async fn render_left_eye_into_gray4(
    gpu: &mut Gpu25DCanvas,
    fb_left: &mut io_local_display::Gray4Canvas,
    gfx: &mut GraphicsBuffers,
    font_ref: Option<&TtfFont>,
    font_data: Option<&FirmwareFontData>,
    shell: &mut IoLocalShell,
    apps: &mut IoLocalAppSet,
    timing: &mut Timing,
) -> Result<PrebuiltLeftEye, GpuError> {
    gpu.set_eye_rows(shell.system().eyes.left, shell.system().eyes.right);
    // Advance atlas frame generation ONCE before Left eye so both eyes share frame-pinned cells.
    gfx.atlas.begin_frame();
    if font_data.is_some_and(|data| !data.in_ram()) {
        // More new letters at once while nothing moves: the page is whole sooner.
        let moving = shell.has_active_animations() || apps.capabilities(shell.active_app()).continuous_render;
        gfx.atlas.set_max_misses_per_frame(io_local_ui::warm::per_frame(moving));
    }
    let overflow_l = record_eye_commands(gpu, gfx, font_ref, font_data, shell, apps, 1.0);
    // Do NOT yield before ringing GC265 CMD_CTRL: `finish_eye_into_gray4_async` immediately
    // yields to Embassy while GC265 hardware renders, overlapping 200 Hz IMU & sensor tasks
    // with GPU execution instead of serializing them ahead of it.
    let stats = gpu
        .finish_eye_into_gray4_async(
            0,
            fb_left.as_bytes_mut(),
            STRIDE,
            MARGIN_LEFT_BYTES,
            DitherMode::Round,
        )
        .await?;
    let (new_glyphs, glyphs_us) = gfx.atlas.frame_new_glyphs();
    let whole = !gfx.atlas.has_deferred_misses() && !shell.transitions().is_active();
    Ok(PrebuiltLeftEye { stats, overflow_l, new_glyphs, glyphs_us, first: timing.drawn(whole) })
}

/// The eye's picture that was moved up or down least, for the mirror, which shows it as it is
/// drawn: the left's, unless the wearer had that one moved. And by how much it was moved.
#[inline(never)]
fn straightest<'a>(gpu: Option<&Gpu25DCanvas>, left: &'a io_local_display::Gray4Canvas, right: &'a io_local_display::Gray4Canvas) -> (&'a io_local_display::Gray4Canvas, i8) {
    let (left_down, right_down) = gpu.map_or((0, 0), Gpu25DCanvas::eye_rows);
    if right_down.unsigned_abs() < left_down.unsigned_abs() { (right, right_down) } else { (left, left_down) }
}

/// Phase A: Overlap Left-eye LCDC QSPI scanout with Right-eye (`-1.0`) GC265 render + Gray4 pack.
///
/// Uses zero-rebuild `StereoTrack` replay (`R1`) whenever valid; on `R0` fallback, Right-eye
/// command recording runs INSIDE the `join` branch so Left-eye QSPI DMA starts immediately and
/// overlaps Right-eye CPU recording + GPU + pack.
#[allow(clippy::too_many_arguments)]
async fn present_left_and_render_right(
    gpu: &mut Gpu25DCanvas,
    display: &mut DisplayController,
    fb_left: &io_local_display::Gray4Canvas,
    fb_right: &mut io_local_display::Gray4Canvas,
    gfx: &mut GraphicsBuffers,
    font_ref: Option<&TtfFont>,
    font_data: Option<&FirmwareFontData>,
    shell: &mut IoLocalShell,
    apps: &mut IoLocalAppSet,
    left: PrebuiltLeftEye,
) -> Result<LeftPresentRightRender, GpuError> {
    let replayed = gpu.can_replay_right_eye() && !left.overflow_l;
    let (scan_y0, scan_rows) = if replayed {
        gpu.last_dirty_row_span()
    } else {
        (0, VIEWPORT_HEIGHT as u16)
    };
    let mut overflow_r = false;
    let (scan_l_res, right_res) = if replayed {
        join(
            display.present_eye_rows_async(Eye::Left, fb_left, scan_y0, scan_rows),
            gpu.replay_right_eye_into_gray4_async(
                fb_right.as_bytes_mut(),
                STRIDE,
                MARGIN_LEFT_BYTES,
                DitherMode::Round,
            ),
        )
        .await
    } else {
        join(
            display.present_eye_rows_async(Eye::Left, fb_left, scan_y0, scan_rows),
            async {
                overflow_r = record_eye_commands(gpu, gfx, font_ref, font_data, shell, apps, -1.0);
                gpu.finish_eye_into_gray4_async(
                    1,
                    fb_right.as_bytes_mut(),
                    STRIDE,
                    MARGIN_LEFT_BYTES,
                    DitherMode::Round,
                )
                .await
            },
        )
        .await
    };

    if left.overflow_l || overflow_r {
        log_println!(
            "[GPU][WARN] command buffer overflow (L={} R={} cmd={}B)",
            left.overflow_l,
            overflow_r,
            left.stats.cmd_bytes
        );
    }
    if let Err(e) = scan_l_res {
        log_println!("[DISP] left present error: {:?}", e);
    }
    let scan_l_us = display.last_scan_us();
    let right_stats = right_res?;

    let combined = GpuFrameStats {
        draw_calls: left.stats.draw_calls.saturating_add(right_stats.draw_calls),
        cmd_bytes: left.stats.cmd_bytes.saturating_add(right_stats.cmd_bytes),
        build_us: left.stats.build_us.saturating_add(right_stats.build_us),
        gpu_us: left.stats.gpu_us.saturating_add(right_stats.gpu_us),
        pack_us: left.stats.pack_us.saturating_add(right_stats.pack_us),
    };

    Ok(LeftPresentRightRender {
        combined,
        scan_l_us,
        scan_y0,
        scan_rows,
        replayed,
    })
}

/// Phase B partner: run next frame's event drain, `shell.tick`, and Left-eye GPU render + pack
/// into `fb_left` (free as soon as `scan_L` finishes) CONCURRENTLY with `scan_R` over QSPI.
#[allow(clippy::too_many_arguments)]
async fn prepare_next_left_eye(
    gpu: &mut Gpu25DCanvas,
    fb_left: &mut io_local_display::Gray4Canvas,
    gfx: &mut GraphicsBuffers,
    font_ref: Option<&TtfFont>,
    font_data: Option<&FirmwareFontData>,
    shell: &mut IoLocalShell,
    apps: &mut IoLocalAppSet,
    pending_event: &mut Option<OsEvent>,
    last_tick_us: &mut u64,
    force_render: bool,
    timing: &mut Timing,
    app_seen: &mut AppId,
) -> Result<(Option<PrebuiltLeftEye>, Option<u8>), GpuError> {
    let mut got_imu_motion = false;
    let mut deferred_ambient: Option<u8> = None;

    if let Some(ev) = pending_event.take() {
        if matches!(ev, OsEvent::ImuMotion { .. }) {
            got_imu_motion = true;
        }
        if let Some(pwm) = apply_os_event_shell(ev, shell, apps) {
            deferred_ambient = Some(pwm);
        }
    }
    while let Ok(ev) = OS_EVENT_CH.try_receive() {
        if matches!(ev, OsEvent::ImuMotion { .. }) {
            got_imu_motion = true;
        }
        if let Some(pwm) = apply_os_event_shell(ev, shell, apps) {
            deferred_ambient = Some(pwm);
        }
    }

    step_shell(shell, apps, last_tick_us, timing, app_seen);

    if !shell.should_power_display() {
        return Ok((None, deferred_ambient));
    }

    if shell.system().debug_hud && !got_imu_motion {
        fresh_angles(shell);
    }

    let need_render = shell.needs_render(apps) || force_render;
    if !need_render {
        return Ok((None, deferred_ambient));
    }

    let prebuilt =
        render_left_eye_into_gray4(gpu, fb_left, gfx, font_ref, font_data, shell, apps, timing).await?;
    Ok((Some(prebuilt), deferred_ambient))
}

/// One try at the panels, told in one line. It holds the processor for about half a second.
#[inline(never)]
fn try_panels(display: &mut DisplayController, panels: &mut PanelStart) -> Result<After, (io_local_display::DisplayError, After)> {
    io_local_boot::watchdog_feed();
    charge_feed::poke();
    let began = display.start();
    io_local_boot::watchdog_feed();
    charge_feed::poke();
    let now_ms = io_local_hal::time::now_ms();
    let after = panels.tried(now_ms, began.is_ok());
    match began {
        Ok(()) => {
            log_println!("[DISP] came up at try {}, {} ms after the start", panels.tries(), now_ms);
            Ok(after)
        }
        Err(e) => {
            log_println!("[DISP] try {} at {} ms: {:?}; again in {} ms", panels.tries(), now_ms, e, panels.wait_ms(now_ms));
            Err((e, after))
        }
    }
}

#[embassy_executor::task]
async fn display_ui_task(nor_jedec_id: [u8; 3], nand_ok: bool) {
    // Let watchdog_task and bluetooth_task bring up live BLE 0xB81D + 0xF3 first.
    Timer::after(Duration::from_millis(500)).await;
    io_local_boot::watchdog_feed();

    // Stock has this rail on before the panels. Here the sensors task was the first to switch it on,
    // a second after the panels' first try.
    let (before, done, after) = io_local_sensors::power::vsensor_before_panels();
    log_println!("[PWR] 3.3 V sensor rail on before the panels: {:?}; PMU word 08 was {:04X?}, now {:04X?}", done, before, after);

    let mut display = DisplayController::new();
    let mut panels = PanelStart::new();
    match try_panels(&mut display, &mut panels) {
        Ok(_) => {
            let d = &display;
            let info = d.info();
            io_local_boot::record_flight_slot(
                0xA0,
                0x5332_304F, // "S20O"
                ((info.board_version as u8 as u32) << 16)
                    | ((info.left_panel_id as u32) << 8)
                    | (info.right_panel_id as u32),
                ((nor_jedec_id[0] as u32) << 16)
                    | ((nor_jedec_id[1] as u32) << 8)
                    | (nor_jedec_id[2] as u32),
                0,
            );
            let (near, medium, far) = d.distances();
            log_println!("[DISP] picture moved (left, right) px: near {:?} middle {:?} far {:?}", near, medium, far);
            log_println!(
                "[DISP] IV654DSF ready | rev={} left_id=0x{:02X} right_id=0x{:02X} supply_bus={:?}",
                info.board_version,
                info.left_panel_id,
                info.right_panel_id,
                info.supply_bus
            );
        }
        Err((e, _)) => {
            let ecode = match e {
                io_local_display::DisplayError::PoweredOff => 1,
                io_local_display::DisplayError::UnexpectedPanelId { left, right } => {
                    0x1000_0000 | ((left as u32) << 8) | (right as u32)
                }
                io_local_display::DisplayError::InvalidRowWindow => 3,
                io_local_display::DisplayError::ScanoutTimeout => 4,
                io_local_display::DisplayError::PanelSetupFailed => 5,
                io_local_display::DisplayError::CommandTimeout => 6,
            };
            io_local_boot::record_flight_slot(
                0xA0,
                0x5332_3045, // "S20E"
                ecode,
                ((nor_jedec_id[0] as u32) << 16)
                    | ((nor_jedec_id[1] as u32) << 8)
                    | (nor_jedec_id[2] as u32),
                0,
            );
            log_println!(
                "[DISP] WARNING: the display did not start: {:?}; everything else goes on, and it is tried again",
                e
            );
        }
    }
    io_local_boot::set_boot_stage(30);

    let fb = take_stereo_buffers().expect("stereo buffers already taken");
    let mut gfx = init_graphics_buffers().expect("graphics buffers already taken");
    // Cap per-frame cold glyph rasterizations to 16 so cold-opening a dense CJK page (such as
    // synced Legado text or notifications) stays smooth at ~60 Hz with progressive reveal over
    // a few frames instead of stalling a single frame with multi-hundred-ms SPI NAND spikes.
    gfx.atlas.set_max_misses_per_frame(16);

    charge_feed::poke();
    io_local_boot::watchdog_feed();
    let mut gpu_opt = match Gpu25DCanvas::init() {
        Ok(gpu) => {
            let info = gpu.info();
            log_println!(
                "[GPU] GC265 online | id=0x{:04X} rev=0x{:04X} cid=0x{:04X} | {}MHz | Gc265Backend + A8 Atlas",
                info.chip_id,
                info.chip_rev,
                info.cid,
                info.freq_mhz
            );
            update_diag(|s| {
                s.gpu_hw = true;
                s.gpu_chip_id = info.chip_id as u16;
            });
            Some(gpu)
        }
        Err(e) => {
            log_println!("[GPU] init failed ({:?}) -> display UI idle", e);
            None
        }
    };

    charge_feed::poke();
    // Yield briefly so bluetooth_task & imu_task stay responsive before NAND LittleFS mount.
    Timer::after(Duration::from_millis(20)).await;
    // Mount offline CJK TrueType font from SPI NAND `nand_font` (PSRAM or NAND-stream, safe ASCII fallback).
    let mounted_font = mount_offline_font(nand_ok).await;
    let font_ready = mounted_font.is_some();
    if let Some(ref mf) = mounted_font {
        store_backup::font_loaded(mf.size_bytes, mf.in_psram);
    }
    let font_ref: Option<&TtfFont> = mounted_font.as_ref().map(|m| &m.ttf);
    let font_data_ref: Option<&FirmwareFontData> = mounted_font.as_ref().map(|m| m.data);

    // Adapt per-frame cold glyph rasterization cap to the active font backing store:
    // - PSRAM (zero-latency RAM): 16 glyphs/frame hydrates a full screen in ~10 frames (< 2 ms/frame).
    // - SPI NAND streaming: 4 glyphs/frame fits inside the ~4–5 ms `scan_R` overlap window so
    //   continuous 60 Hz scrolling never stutters when new CJK lines enter the bottom fade zone.
    // (`render_left_eye_into_gray4` sets it for each frame: more while nothing moves.)
    gfx.atlas.set_clock(clock_us_low);
    // The common letters, got ready one by one while nothing happens.
    let mut warm = WarmUp::new();
    if font_data_ref.is_none_or(|data| data.in_ram()) {
        warm.stop();
    }

    // Construct IoLocalAppSet + IoLocalShell inside a `#[inline(never)]` helper so LLVM never
    // hoists one-time init temporaries into `display_ui_task`'s persistent async stack frame.
    let (apps, shell) = init_os_runtime();
    // The switches kept over a restart (`saved`): read from the storage chip, before the first frame.
    saved::load_settings(shell.system_mut());
    black_box::tell();
    dash::start();
    prompter::start();

    shell.system_mut().font_ready = font_ready;
    // "Look around" comes back as the wearer left it.
    let saved_look_around = shell.system().look_around;
    shell.system_mut().look_around = kept::look_around(saved_look_around);
    update_diag(|s| s.font_ready = font_ready);

    // Sync initial hardware display & IMU atomics from Shell defaults.
    let mut panel_heat = display_care::Heat::start();
    let init_settings = shell.settings_sync();
    let factory_depth = shell.system().factory_depth;
    CROWN_LEVEL_ATOMIC.store(shell.system().crown_level.min(2), Ordering::Relaxed);
    if factory_depth {
        apply_hardware_setting(HardwareSetting::FactoryDepth(true), &mut display);
    }
    apply_hardware_setting(HardwareSetting::Eyes(shell.system().eyes), &mut display);
    apply_hardware_setting(
        HardwareSetting::All(init_settings),
        &mut display,
    );
    // Also when it is the level that `display_care` begins with.
    display.set_brightness(init_settings.brightness);
    if let Some(ref mf) = mounted_font {
        log_println!(
            "[OS] io-local Shell active | app={:?} font='{}' ({}KiB {}) br={} dist={}",
            shell.active_app(),
            mf.name,
            mf.size_bytes / 1024,
            if mf.in_psram { "PSRAM" } else { "NAND" },
            init_settings.brightness,
            shell.system().distance_label()
        );
    } else {
        log_println!(
            "[OS] io-local Shell active | app={:?} font=ASCII br={} dist={}",
            shell.active_app(),
            init_settings.brightness,
            shell.system().distance_label()
        );
    }

    let (fb_left, fb_right) = (&mut fb.left, &mut fb.right);
    let mut gpu_consec_errors: u8 = 0;
    let mut first_frame_logged = false;
    let mut first_idle_logged = false;
    let mut pending_event: Option<OsEvent> = None;
    let mut prebuilt_left: Option<PrebuiltLeftEye> = None;
    let mut last_tick_us = io_local_hal::time::now_us();
    let mut fps_win_start_us = last_tick_us;
    let mut fps_win_frames: u32 = 0;
    let mut timing = Timing::new();
    let mut app_seen = shell.active_app();
    let mut wake_event_us = last_tick_us;

    loop {
        // 0. Fast Rust BLE OTA pause guard: give BLE 100% CPU & bus bandwidth during transfer.
        if FAST_OTA_ACTIVE.load(Ordering::Relaxed) {
            if prebuilt_left.take().is_some()
                && let Some(ref mut gpu) = gpu_opt
            {
                gpu.invalidate_tile_history();
            }
            if let Some(ref mut gpu) = gpu_opt {
                gpu.sleep();
            }
            display.end_streaming();
            Timer::after(Duration::from_millis(100)).await;
            last_tick_us = io_local_hal::time::now_us();
            continue;
        }

        // Before the phone's messages are taken, which may ask for it.
        shell.system_mut().extra_memory_note = extra_memory::note();
        shell.system_mut().mirroring = mirror::on();
        if let Some(agents) = io_local_app_dashboard::board().has_agents() {
            shell.system_mut().agents = agents;
        }
        let mut prebuilt = prebuilt_left.take();
        let mut got_imu_motion = false;
        let mut tick_now_us = last_tick_us;

        if prebuilt.is_none() {
            // 1. Drain wakeup event + all queued OS events into IoLocalShell & apps.
            if let Some(ev) = pending_event.take() {
                if matches!(ev, OsEvent::ImuMotion { .. }) {
                    got_imu_motion = true;
                }
                apply_os_event(
                    ev,
                    shell,
                    apps,
                    &mut display,
                );
            }
            while let Ok(ev) = OS_EVENT_CH.try_receive() {
                if matches!(ev, OsEvent::ImuMotion { .. }) {
                    got_imu_motion = true;
                }
                apply_os_event(
                    ev,
                    shell,
                    apps,
                    &mut display,
                );
            }

            // 2. Advance shell timers, springs, transitions, and active app.
            //    Keep wall-clock accurate across arbitrarily long static idle sleeps (>0.30s) while
            //    keeping spring/animation physics clamped to <=0.30s per step.
            // Speech the microphone hears now, for the dashboard's listening mark.
            shell.system_mut().speech_level = heard::level(io_local_hal::time::now_ms() as u32);
            // The way the head faces, for the walking arrow and the About line: `None` unless
            // the compass is set up and was read in the last three seconds.
            {
                let heading = compass::heading();
                let sys = shell.system_mut();
                sys.compass_deg = heading.map(|(deg, _)| deg);
                sys.compass_true = heading.is_some_and(|(_, true_north)| true_north);
                sys.compass_set_up = compass::set_up();
            }
            step_shell(shell, apps, &mut last_tick_us, &mut timing, &mut app_seen);
            tick_now_us = last_tick_us;
        }
        if let Some(minute) = timing.minute(io_local_hal::time::now_us()) {
            log_println!("[UI] {}", minute);
        }

        // 3. Dispatch outbound hardware settings, BLE pushes, and stock rollback requests.
        dispatch_shell_outbound(shell, &mut display).await;
        kept::keep(shell.system().look_around);
        marks::step(shell);
        display_care::map_in_front(shell.shows_map());
        // The panels' own heat, looked at between frames once a minute while they are on.
        let heat_now_ms = io_local_hal::time::now_ms();
        panel_heat.step(&mut display, heat_now_ms);

        // 4. Sync power-gating atomics & diagnostics telemetry.
        let may_power = !panel_heat.held_off(heat_now_ms) && !battery_care::must_rest();
        let wanted = shell.should_power_display() && may_power;
        // Panels that do not answer are tried again: soon at first, then ever more seldom, and
        // when the display is asked for. Until they do, the shell runs with the display dark.
        if panels.due(heat_now_ms, wanted) && may_power {
            let after = match try_panels(&mut display, &mut panels) {
                Ok(after) | Err((_, after)) => after,
            };
            match after {
                After::FirstPicture => shell.wake_to_active(apps),
                After::Rest => shell.sleep_immediate(),
                After::Back | After::Soon => {}
            }
        }
        let should_power = shell.should_power_display() && may_power && panels.up();
        let active_app = shell.active_app();
        let pwr_state = shell.power_state();
        let need_motion = should_power
            && pwr_state == PowerState::Active
            && {
                let caps = apps.capabilities(active_app);
                caps.imu_pointer || caps.uses_imu_spatial
            };

        SCREEN_ACTIVE_ATOMIC.store(should_power, Ordering::Relaxed);
        if should_power {
            // power: full pace before the display is started, and for as long as it is on.
            pace::display_wanted();
        }
        IMU_NEED_MOTION_ATOMIC.store(need_motion, Ordering::Relaxed);
        let hosted_motion = if should_power && shell.hosted_in_front() { apps.hosted.motion() } else { [0; 4] };
        HOSTED_MOTION_ATOMIC.store(u32::from_le_bytes(hosted_motion), Ordering::Relaxed);
        let debug_hud = shell.system().debug_hud;
        update_diag(|s| {
            s.active_app = active_app.as_u8();
            s.debug_hud = debug_hud;
            s.power_state = match pwr_state {
                PowerState::Off => 0,
                PowerState::Glance => 1,
                PowerState::Active => 2,
            };
        });

        // A saved switch that was just changed is noted, to be written a few seconds on.
        saved::watch(shell.system());
        dash::watch(shell.system_mut());
        prompter::watch(&mut apps.prompter);

        // 5. Display Power-Off State: cut micro-LED rails & block with ZERO wakeups until input!
        //    Call `power_off()` BEFORE `end_streaming()` so LCDC IRQs are cleared while bus clocks
        //    are still ungated on real BEST1700 silicon.
        if !should_power {
            if prebuilt.take().is_some()
                && let Some(ref mut gpu) = gpu_opt
            {
                gpu.invalidate_tile_history();
            }
            if let Some(ref mut gpu) = gpu_opt {
                gpu.sleep();
            }
            if display.is_powered() {
                log_println!("[DISP] sleep -> panel power_off");
                display.power_off();
            }
            display.end_streaming();
            fps_win_frames = 0;
            fps_win_start_us = io_local_hal::time::now_us();
            shell.system_mut().fps_x10 = 0;
            update_diag(|s| {
                s.fps_x10 = 0;
                s.frame_total_us = 0;
            });

            let sleep_enter_us = io_local_hal::time::now_us();
            let wake_ev = if panels.up() {
                Some(OS_EVENT_CH.receive().await)
            } else {
                // Not before the next try; nor at once, should the panels have to rest just then.
                let now_ms = io_local_hal::time::now_ms();
                let wait = if may_power { panels.wait_ms(now_ms).max(20) } else { 30_000 };
                match select(OS_EVENT_CH.receive(), Timer::after(Duration::from_millis(wait))).await {
                    Either::First(ev) => Some(ev),
                    Either::Second(()) => None,
                }
            };
            let wake_now_us = io_local_hal::time::now_us();
            let slept_s = (wake_now_us.wrapping_sub(sleep_enter_us) as f32) * 1e-6;
            if slept_s > 0.0 {
                shell.advance_clock(slept_s);
            }
            pending_event = wake_ev;
            last_tick_us = wake_now_us;
            wake_event_us = wake_now_us;
            continue;
        }

        // 6. Display Power-On Recovery when waking from Off -> Glance/Active.
        //    The first picture after a start comes this way too: `init` leaves the panels off.
        if !display.is_powered() {
            prebuilt = None;
            timing.began(Of::Wake, wake_event_us);
            io_local_boot::watchdog_feed();
            // The panels' start holds the processor for about 0.3 s.
            charge_feed::poke();
            match display.power_on() {
                Ok(()) => {
                    // From the chosen level the light moves it again.
                    display_care::woke();
                    display.set_brightness(shell.system().brightness);
                    display.set_distance(distance_preset_from_u8(shell.system().distance_preset));
                    if let Some(ref mut gpu) = gpu_opt {
                        gpu.invalidate_tile_history();
                    }
                    // Reset `last_tick_us` after the ~175 ms blocking panel power-up so wake
                    // entrance springs (Glance split-slide / Active optical expand) play smoothly
                    // from frame 1 instead of jumping past 85% of their duration.
                    let post_wake_us = io_local_hal::time::now_us();
                    let power_on_s = (post_wake_us.wrapping_sub(last_tick_us) as f32) * 1e-6;
                    if power_on_s > 0.0 {
                        shell.advance_clock(power_on_s);
                    }
                    last_tick_us = post_wake_us;
                    tick_now_us = post_wake_us;
                    log_println!(
                        "[DISP] wake -> panel power_on (br={} dist={})",
                        shell.system().brightness,
                        shell.system().distance_label()
                    );
                    if !first_frame_logged {
                        display.log_panel_setup();
                    }
                }
                Err(e) => {
                    log_println!("[DISP] wake power_on error: {:?}", e);
                    let _ = panels.tried(io_local_hal::time::now_ms(), false);
                    continue;
                }
            }
        }

        if prebuilt.is_none() {
            // Keep live IMU angles fresh in the optional top-left Debug HUD even in apps that do
            // not request continuous `ImuMotion` delivery (e.g. Music or Glance).
            if shell.system().debug_hud && !got_imu_motion {
                fresh_angles(shell);
            }

            // 7. True Dirty-Driven Zero-Redraw Gate: sleep GPU & QSPI clocks whenever scene is
            //    static and all cold glyphs have finished hydrating!
            let need_render = shell.needs_render(apps) || gfx.atlas.has_deferred_misses();
            if !need_render {
                if let Some(ref mut gpu) = gpu_opt {
                    gpu.sleep();
                }
                display.end_streaming();
                if first_frame_logged && !first_idle_logged {
                    first_idle_logged = true;
                    log_println!("[DISP] static scene -> GPU & QSPI clock-gated (zero redraw)");
                }
                if tick_now_us.wrapping_sub(fps_win_start_us) >= 500_000 {
                    fps_win_frames = 0;
                    fps_win_start_us = tick_now_us;
                    shell.system_mut().fps_x10 = 0;
                    update_diag(|s| s.fps_x10 = 0);
                }
                let mut sleep_ms = shell.recommended_sleep_ms().max(16) as u64;
                // While speech is heard, and a moment after, the dashboard's listening mark
                // changes ten times a second: look in that often (nothing is drawn unless it
                // has changed).
                if active_app == AppId::Dashboard && heard::lately(io_local_hal::time::now_ms() as u32, 900) {
                    sleep_ms = sleep_ms.min(100);
                }
                if let Some(ms) = dash::look_in_ms() {
                    sleep_ms = sleep_ms.min(ms.max(16) as u64);
                }
                // The display is at rest and its picture whole: what the mirror still owes of it.
                let (eye, down) = straightest(gpu_opt.as_ref(), fb_left, fb_right);
                mirror::offer(eye, down, false);
                if let Some(ms) = mirror::look_in_ms() {
                    sleep_ms = sleep_ms.min(ms.max(16) as u64);
                }
                // The wait is as long as it ever was. Until the common letters are ready it is
                // spent on them, a letter at a time, and any event ends that as it ends the wait.
                let wait_until_ms = io_local_hal::time::now_ms() + sleep_ms;
                while pending_event.is_none()
                    && warm.due(io_local_hal::time::now_ms(), FAST_OTA_ACTIVE.load(Ordering::Relaxed), !OS_EVENT_CH.is_empty())
                    && io_local_hal::time::now_ms() + warm::GAP_MS < wait_until_ms
                {
                    if let Either::First(ev) = select(OS_EVENT_CH.receive(), Timer::after(Duration::from_millis(warm::GAP_MS))).await {
                        pending_event = Some(ev);
                    } else if !FAST_OTA_ACTIVE.load(Ordering::Relaxed)
                        && let Some((ch, size)) = warm.take()
                    {
                        if !gfx.atlas.warm(font_ref, font_data_ref, ch, size) {
                            warm.stop();
                        }
                        // As after a frame's new letters: the GPU is to see them.
                        cortex_m::asm::dsb();
                        if !warm.left() {
                            log_println!("[UI] common letters ready");
                        }
                    }
                }
                if pending_event.is_some() {
                    continue;
                }
                let sleep_ms = wait_until_ms.saturating_sub(io_local_hal::time::now_ms()).max(1);
                if let Either::First(ev) = select(
                    OS_EVENT_CH.receive(),
                    Timer::after(Duration::from_millis(sleep_ms)),
                )
                .await
                {
                    pending_event = Some(ev);
                }
                continue;
            }
        }

        // 8. Active 3-Way Pipelined Stereoscopic Render:
        //    Phase A: `scan_L(N)` || `replay_R(N)` (or `build_R+gpu_R+pack_R` on R0)
        //    Phase B: `scan_R(N)` || `prepare_L(N+1)` (overlaps next frame's tick/build/gpu/pack!)
        let frame_start_us = io_local_hal::time::now_us();
        if let Some(ref mut gpu) = gpu_opt {
            display.begin_streaming();
            let left_res = match prebuilt {
                Some(p) => Ok(p),
                None => {
                    render_left_eye_into_gray4(
                        gpu,
                        fb_left,
                        &mut gfx,
                        font_ref,
                        font_data_ref,
                        shell,
                        apps,
                        &mut timing,
                    )
                    .await
                }
            };
            let (first, new_glyphs, glyphs_us) = left_res.as_ref().map_or((First::default(), 0, 0), |left| (left.first, left.new_glyphs, left.glyphs_us));
            let phase_a_res = match left_res {
                Ok(left) => {
                    present_left_and_render_right(
                        gpu,
                        &mut display,
                        &*fb_left,
                        fb_right,
                        &mut gfx,
                        font_ref,
                        font_data_ref,
                        shell,
                        apps,
                        left,
                    )
                    .await
                }
                Err(e) => Err(e),
            };

            match phase_a_res {
                Ok(pr) => {
                    gpu_consec_errors = 0;
                    shell.finish_frame(apps);
                    let had_deferred_misses = gfx.atlas.has_deferred_misses();
                    let left_shown_us = io_local_hal::time::now_us();

                    // Populate Debug HUD telemetry before Phase B builds Frame N+1 so the HUD
                    // reflects Frame N's latest timings immediately.
                    {
                        let sys = shell.system_mut();
                        sys.perf_build_us = pr.combined.build_us;
                        sys.perf_gpu_us = pr.combined.gpu_us;
                        sys.perf_pack_us = pr.combined.pack_us;
                        sys.perf_scan_us = pr.scan_l_us.saturating_mul(2);
                        sys.perf_draws = pr.combined.draw_calls;
                        sys.perf_replayed = pr.replayed;
                        sys.perf_atlas_hits = gfx.atlas.cache_hits();
                        sys.perf_atlas_misses = gfx.atlas.cache_misses();
                        sys.perf_atlas_evicts = gfx.atlas.evictions();
                    }

                    let pipeline_next = !FAST_OTA_ACTIVE.load(Ordering::Relaxed)
                        && shell.should_power_display()
                        && (had_deferred_misses
                            || shell.has_active_animations()
                            || pending_event.is_some()
                            || !OS_EVENT_CH.is_empty()
                            || (shell.power_state() == PowerState::Active
                                && apps.capabilities(shell.active_app()).continuous_render));

                    let mut next_gpu_err: Option<GpuError> = None;
                    if pipeline_next {
                        let (scan_r_res, next_left_res) = join(
                            display.present_eye_rows_async(
                                Eye::Right,
                                &*fb_right,
                                pr.scan_y0,
                                pr.scan_rows,
                            ),
                            prepare_next_left_eye(
                                gpu,
                                fb_left,
                                &mut gfx,
                                font_ref,
                                font_data_ref,
                                shell,
                                apps,
                                &mut pending_event,
                                &mut last_tick_us,
                                            had_deferred_misses,
                                &mut timing,
                                &mut app_seen,
                            ),
                        )
                        .await;
                        if let Err(e) = scan_r_res {
                            log_println!("[DISP] right present error: {:?}", e);
                        }
                        match next_left_res {
                            Ok((next_prebuilt, deferred_ambient)) => {
                                prebuilt_left = next_prebuilt;
                                if let Some(hw_pwm) = deferred_ambient
                                    && display_care::follows()
                                    && display.is_powered()
                                {
                                    display.set_brightness(hw_pwm);
                                }
                            }
                            Err(e) => {
                                next_gpu_err = Some(e);
                            }
                        }
                    } else if let Err(e) = display
                        .present_eye_rows_async(Eye::Right, &*fb_right, pr.scan_y0, pr.scan_rows)
                        .await
                    {
                        log_println!("[DISP] right present error: {:?}", e);
                    }

                    let scan_total_us = pr.scan_l_us.saturating_add(display.last_scan_us());
                    shell.system_mut().perf_scan_us = scan_total_us;
                    let parts = Parts {
                        layout: pr.combined.build_us.saturating_sub(glyphs_us),
                        glyphs: glyphs_us,
                        new_glyphs,
                        gpu: pr.combined.gpu_us,
                        pack: pr.combined.pack_us,
                        send: scan_total_us,
                        // Both eyes have their picture; the left's buffer holds this one or,
                        // whole, the next.
                        mirror: if next_gpu_err.is_none() {
                            let (eye, down) = straightest(Some(&*gpu), fb_left, fb_right);
                            mirror::offer(eye, down, true)
                        } else {
                            0
                        },
                    };
                    let one_eye_us = if pr.replayed { parts.layout } else { parts.layout / 2 };
                    if dash::frame(one_eye_us) {
                        timing.made(one_eye_us);
                    }
                    // The right eye's picture followed the left's by the time it took to send,
                    // whatever was done beside that.
                    if let Some(line) = timing.shown(first, left_shown_us + display.last_scan_us() as u64, parts) {
                        log_println!("[UI] {}", line);
                    }
                    update_diag(|s| {
                        s.gpu_last_build_us = pr.combined.build_us;
                        s.gpu_last_us = pr.combined.gpu_us;
                        s.gpu_last_pack_us = pr.combined.pack_us;
                        s.disp_last_scan_us = scan_total_us;
                        s.gpu_last_draws = pr.combined.draw_calls;
                    });

                    if !first_frame_logged {
                        first_frame_logged = true;
                        log_println!(
                            "[DISP] first stereo frame rendered via Gc265Backend (draws={} build={}us gpu={}us pack={}us scan={}us replay={})",
                            pr.combined.draw_calls,
                            pr.combined.build_us,
                            pr.combined.gpu_us,
                            pr.combined.pack_us,
                            scan_total_us,
                            pr.replayed
                        );
                    }

                    let fc = display.frame_count();
                    if fc == 1 {
                        io_local_boot::set_boot_stage(31);
                        log_println!("[DISP] first stereo frame scanned out (1080x220 Gray4)");
                    } else if fc == 2 {
                        io_local_boot::set_boot_stage(32);
                    }

                    // Rolling 500 ms FPS telemetry meter.
                    fps_win_frames = fps_win_frames.saturating_add(1);
                    let end_us = io_local_hal::time::now_us();
                    let elapsed_us = end_us.wrapping_sub(fps_win_start_us);
                    if elapsed_us >= 500_000 {
                        let fps_x10 = ((fps_win_frames as u64).saturating_mul(10_000_000)
                            / elapsed_us.max(1))
                        .min(9999) as u16;
                        let avg_frame_us = (elapsed_us / (fps_win_frames.max(1) as u64)) as u32;
                        shell.system_mut().fps_x10 = fps_x10;
                        update_diag(|s| {
                            s.fps_x10 = fps_x10;
                            s.frame_total_us = avg_frame_us;
                        });
                        fps_win_start_us = end_us;
                        fps_win_frames = 0;
                    }

                    if let Some(e) = next_gpu_err {
                        prebuilt_left = None;
                        gpu_consec_errors = gpu_consec_errors.saturating_add(1);
                        log_println!("[GPU] pipelined left-eye error ({:?}) -> recovering", e);
                        gpu.invalidate_tile_history();
                        gpu.sleep();
                        display.end_streaming();
                        if gpu_consec_errors >= 3 {
                            log_println!("[GPU] disabling HW GPU after 3 consecutive errors");
                            gpu_opt = None;
                            update_diag(|s| {
                                s.gpu_hw = false;
                                s.gpu_last_us = 0;
                                s.gpu_last_pack_us = 0;
                                s.gpu_last_draws = 0;
                            });
                        }
                        continue;
                    }

                    // Pace active animations & continuous apps (~60 Hz, microsecond precision)
                    // while staying instantaneously interruptible by incoming OS events.
                    // Skip pacing sleep while cold glyphs are hydrating so new CJK screens finish
                    // filling in 2-4 frames without artificial delay.
                    let still_hydrating = had_deferred_misses || gfx.atlas.has_deferred_misses();
                    if still_hydrating {
                        yield_now().await;
                    } else {
                        let target_us = (shell.recommended_sleep_ms() as u64) * 1_000;
                        let frame_us = end_us.wrapping_sub(frame_start_us);
                        if target_us > frame_us && target_us <= 50_000 {
                            if let Either::First(ev) = select(
                                OS_EVENT_CH.receive(),
                                Timer::after(Duration::from_micros(target_us - frame_us)),
                            )
                            .await
                            {
                                pending_event = Some(ev);
                            }
                        } else {
                            yield_now().await;
                        }
                    }
                }
                Err(e) => {
                    prebuilt_left = None;
                    gpu_consec_errors = gpu_consec_errors.saturating_add(1);
                    log_println!("[GPU] stereo frame error ({:?}) -> recovering", e);
                    gpu.invalidate_tile_history();
                    gpu.sleep();
                    display.end_streaming();
                    if gpu_consec_errors >= 3 {
                        log_println!("[GPU] disabling HW GPU after 3 consecutive errors");
                        gpu_opt = None;
                        update_diag(|s| {
                            s.gpu_hw = false;
                            s.gpu_last_us = 0;
                            s.gpu_last_pack_us = 0;
                            s.gpu_last_draws = 0;
                        });
                    }
                }
            }
        } else {
            // Hardware GPU unavailable; finish logical frame and sleep cleanly.
            shell.finish_frame(apps);
            let sleep_ms = shell.recommended_sleep_ms().max(33) as u64;
            if let Either::First(ev) = select(
                OS_EVENT_CH.receive(),
                Timer::after(Duration::from_millis(sleep_ms)),
            )
            .await
            {
                pending_event = Some(ev);
            }
        }
    }
}

// An update never reaches what must not be written, nor the package store.
const _: () = {
    use io_local_boot::fast_ota::{FAST_OTA_LATCH_OFFSET, FAST_OTA_NOR_END, FAST_OTA_NOR_OFFSET};
    use io_local_storage::guard::{WRITABLE_NOR_RANGE, touches_never_write};
    assert!(!touches_never_write(FAST_OTA_NOR_OFFSET, FAST_OTA_NOR_END - FAST_OTA_NOR_OFFSET));
    // The latch is a sector of 4 KiB, or 8 on two chips.
    assert!(!touches_never_write(FAST_OTA_LATCH_OFFSET, 0x2000));
    assert!(FAST_OTA_NOR_END <= WRITABLE_NOR_RANGE.0 && FAST_OTA_LATCH_OFFSET + 0x2000 <= WRITABLE_NOR_RANGE.0);
};

// ============================================================================
// Main Entrypoint (called by `io-local-boot` after MPU, Cache, Guard & Analog)
// ============================================================================
#[unsafe(no_mangle)]
pub extern "C" fn io_local_main() -> ! {
    io_local_boot::set_boot_stage(10);
    // Before anything that takes time: the batteries stop charging unless they are told not to.
    charge_feed::first();
    black_box::start();
    link_ends::start();

    let analog = io_local_boot::last_analog_report();
    io_local_hal::log_plain!(
        "[SAFETY] os={} | mpu={} ({} regs) | trial={:?} | analog={} | bt_blob={}",
        IO_LOCAL_OS_VERSION,
        io_local_boot::mpu::is_enabled(),
        io_local_boot::mpu::region_count(),
        io_local_boot::trial_state(),
        analog.state.as_str(),
        io_local_bt::has_embedded_radio_blob()
    );

    // 1. Read-only storage & safety audit (NOR, SPI NAND bring-up, OTAV, Factory)
    let storage = io_local_storage::audit_storage();
    storage.log_report();
    store_backup::remember(&storage);
    io_local_boot::record_flight_slot(
        0x90,
        0x5331_304F, // "S10O"
        ((storage.nor_jedec_id[0] as u32) << 16)
            | ((storage.nor_jedec_id[1] as u32) << 8)
            | (storage.nor_jedec_id[2] as u32),
        if storage.nor_dual_chip { 1 } else { 0 },
        storage.ap_boot_magic,
    );
    io_local_boot::set_boot_stage(20);

    log_println!("[MAIN] Spawning 5 Embassy tasks (watchdog, bt, display_ui, imu, sensors)...");
    unsafe {
        // The library's own thread executor, written out: run what is ready, then sleep until
        // an interrupt or a woken task (`wfe`), with the sleep timed for the log. The value
        // given is the one the library's waker takes to mean "the thread executor": it then
        // sends the event that ends the `wfe` (embassy-executor 0.10.0, `platform/cortex_m.rs`,
        // `THREAD_PENDER`; the version is fixed by Cargo.lock).
        let executor: &'static embassy_executor::raw::Executor =
            (*core::ptr::addr_of_mut!(EXECUTOR)).write(embassy_executor::raw::Executor::new(usize::MAX as *mut ()));
        let spawner: Spawner = executor.spawner();
        spawner.spawn(charge_feed::task().unwrap());
        spawner.spawn(watchdog_task().unwrap());
        spawner.spawn(bluetooth_task().unwrap());
        spawner.spawn(display_ui_task(storage.nor_jedec_id, storage.nand_ok()).unwrap());
        spawner.spawn(imu_task().unwrap());
        spawner.spawn(sensors_task().unwrap());
        spawner.spawn(clip_task().unwrap());
        // A diagnostic: never worth a crash if it cannot be started.
        if let Ok(task) = mic_probe_task() {
            spawner.spawn(task);
        }
        // The extra memory's check and trial, asleep until one is due: the same.
        if let Ok(task) = extra_memory::task() {
            spawner.spawn(task);
        }
        // Writes changed settings to the storage chip; asleep until one changes.
        if let Ok(task) = dash::task() {
            spawner.spawn(task);
        }
        if let Ok(task) = prompter::task() {
            spawner.spawn(task);
        }
        if let Ok(task) = saved::task() {
            spawner.spawn(task);
        }
        // A copy of the picture for the phone; asleep until Lens asks for it.
        if let Ok(task) = mirror::task() {
            spawner.spawn(task);
        }
        loop {
            executor.poll();
            power_log::sleep_until_event();
        }
    }
}
