//! Inter-task Embassy event channels, cancel-safe BLE outbound queue, live hardware setting
//! atomics, and shared diagnostic telemetry snapshot for `io-local-firmware`.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32};

use critical_section::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use io_local_display::DistancePreset;
use io_local_protocol::music::MusicControl;
use io_local_protocol::notify::NotifyMessage;
use io_local_protocol::system::{GlassesStatus, OwnSettings, SettingsSync, SystemMessage};
use io_local_protocol::AppPayload;

/// Unified OS event delivered to `display_ui_task` (`IoLocalShell` + `IoLocalAppSet`).
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum OsEvent {
    // --- Optical crown, button & hall inputs ---
    CrownRotate(i16),
    /// The crown stood still before the turn that follows.
    CrownTurnBegins,
    /// A short press has ended; another may follow.
    CrownFirstPress,
    /// None followed.
    CrownPressSettled,
    CrownDoubleClick,
    CrownHoldUpdate {
        holding: bool,
        dt_s: f32,
    },
    TempleFolded(bool),

    // --- 200 Hz IMU gestures & gated 3DoF motion ---
    WakeGesture,
    ShakeSleep,
    NodConfirm,
    /// The head came up, and the hosted app in front asked to be told.
    GlanceUp,
    TempleTap,
    /// Too soon after the last to be a tap of its own, too late to be its rebound.
    TempleTapAgain,
    ImuMotion {
        yaw_deg: f32,
        pitch_deg: f32,
        roll_deg: f32,
        yaw_rate_dps: f32,
        pitch_rate_dps: f32,
        dt_s: f32,
    },

    // --- Bidirectional BLE `io-local-protocol` inbound ---
    BleConnected(bool),
    SystemMsg(SystemMessage),
    NotifyMsg(NotifyMessage),
    AppMsg(AppPayload),
    /// The phone has the mark by this name.
    MarkTaken(u32),
    /// What the phone plays is another (`io_local_app_dashboard::playing`).
    NowPlaying,

    // --- Periodic sensor telemetry ---
    TelemetryUpdate {
        bat_l: u8,
        bat_r: u8,
        bat_mv: u16,
        lux: u16,
        temple_open: bool,
    },
    /// Smooth W1160 ambient auto-brightness hardware PWM (`24..=255`).
    /// Applied directly to `IV654DSF` reg `0x3E` with ZERO GPU/framebuffer redraws.
    AmbientBrightness(u8),
    /// A timer on the dashboard has a new second to show, or the time or an alarm is news
    /// (`clock::tell` has it).
    TimerTick,
    /// A dashboard is being made in Lens and is to be seen: it comes to the front, with the display
    /// on, when that begins, and the display stays on while it is being changed.
    ShowHome { begins: bool },
}

/// Glasses -> Phone outbound push messages transmitted cancel-safely by `bluetooth_task`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BleOutbound {
    /// Something the wearer did in the dashboard (`0xF2`, kind 7).
    DashboardAction(io_local_app_sdk::DashboardAction),
    /// A moment the wearer marked (`0xF2`, kind 7).
    Mark(io_local_shell::mark::Mark),
    /// A to-do added on the glasses (`0xF2`, kind 7).
    TodoAdd(io_local_app_dashboard::Add),
    /// About the hosted app (`0xF1`, app tag `0x04`).
    Hosted(io_local_protocol::HostedReply),
    MusicControl(MusicControl),
    GlassesStatus(GlassesStatus),
    SettingsSync(SettingsSync),
    OwnSettings(OwnSettings),
    /// How the alarms stand, as they do when it is sent.
    Alarms,
    /// The rules for alerts, sent with how far up the wearer looks now.
    AlertRules(io_local_protocol::alerts::AlertRules),
    /// A button of one of the phone's notifications, for the phone itself.
    PressNotification { uid: u32, positive: bool },
    /// A ready reply to one: the phone is asked whom it is from, and Lens then sends it.
    Reply { uid: u32 },
    /// About dashboards made in Lens (`0xF1`, app tag `0x05`): how things stand, half of the
    /// slots; and what became of a message.
    Dashboards { part: u8 },
    DashboardAnswer(io_local_layout::link::Answer),
    /// About the teleprompter (`0xF1`, app tag `0x07`): two scripts of its list, what became of a
    /// message, and where the open one is.
    PrompterScripts { part: u8 },
    PrompterAnswer(io_local_app_prompter::desk::Answer),
    PrompterWhere(io_local_protocol::PrompterWhere),
    /// The microphone stream has blocks the phone has not read (`0xF3`, kind 34); `head` is
    /// the number of the next block to be finished.
    AudioReady { head: u32 },
    /// Raw motion for the hosted app in front, from `hosted_head`.
    HostedSamples,
}

/// Primary inbound event channel feeding `display_ui_task`.
pub static OS_EVENT_CH: Channel<CriticalSectionRawMutex, OsEvent, 24> = Channel::new();

/// Cancel-safe outbound BLE push channel drained by `bluetooth_task`.
pub static BLE_OUTBOUND_CH: Channel<CriticalSectionRawMutex, BleOutbound, 12> = Channel::new();

// ============================================================================
// Live Hardware Settings & Cross-Task Power-Gating Atomics
// ============================================================================

/// Active pitch-wake mode (`0 = Off`, `1 = HeadUp`, `2 = HeadDown`).
pub static WAKE_MODE_ATOMIC: AtomicU8 = AtomicU8::new(1);

/// Auto-wake pitch threshold angle in degrees (`0..=60`, default `19`).
pub static WAKE_ANGLE_ATOMIC: AtomicU8 = AtomicU8::new(19);

/// Temple side-tap sensitivity (`0 = Low`, `1 = Medium`, `2 = High`).
pub static TAP_SENS_ATOMIC: AtomicU8 = AtomicU8::new(1);

/// How far the crown is turned for one step (`0 = Light`, `1 = Medium`, `2 = Firm`).
pub static CROWN_LEVEL_ATOMIC: AtomicU8 = AtomicU8::new(io_local_sensors::DEFAULT_CROWN_LEVEL);

/// True while the foreground app actively consumes `ImuMotion`.
pub static IMU_NEED_MOTION_ATOMIC: AtomicBool = AtomicBool::new(true);

/// What the hosted app in front asked to be told of the head's movements (`HostedAppHost::motion`,
/// its four bytes); 0 while there is no such app on a lit display.
pub static HOSTED_MOTION_ATOMIC: AtomicU32 = AtomicU32::new(0);

/// True while the waveguide display is logically powered (`should_power_display()`).
pub static SCREEN_ACTIVE_ATOMIC: AtomicBool = AtomicBool::new(true);

/// True while the glasses temples are open (unfolded); `false` throttles IMU to 50 Hz.
pub static TEMPLE_OPEN_ATOMIC: AtomicBool = AtomicBool::new(true);

/// True while Fast Rust BLE OTA (`0xF3 kind=10..12`) is transferring chunks into DTCM.
pub static FAST_OTA_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Probed IMU `WHO_AM_I` register byte reported to flight recorder.
pub static IMU_WHO_AM_I: AtomicU8 = AtomicU8::new(0);

/// Non-blockingly post an [`OsEvent`] to `display_ui_task`.
#[inline]
pub fn post_os_event(ev: OsEvent) {
    let _ = OS_EVENT_CH.try_send(ev);
}

/// Non-blockingly enqueue a [`BleOutbound`] push for `bluetooth_task`.
#[inline]
pub fn post_ble_outbound(msg: BleOutbound) {
    let _ = BLE_OUTBOUND_CH.try_send(msg);
}

// ============================================================================
// Shared Compact Telemetry Snapshot (for `watchdog_task` & BLE `0xF3` Diag)
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct DiagTelemetry {
    pub active_app: u8,
    pub power_state: u8, // 0 = Off, 1 = Glance, 2 = Active
    /// The "Debug HUD" setting: with it on the [SYS] line is logged every second.
    pub debug_hud: bool,
    pub crown_pos: i32,
    pub battery_left_pct: u8,
    pub battery_right_pct: u8,
    pub battery_mv: u16,
    pub battery_valid: bool,
    pub ble_connected: bool,
    pub ble_ready: bool,
    pub ble_status: &'static str,
    pub distance_mode: DistancePreset,
    pub temple_open: bool,
    pub light_lux: u16,
    pub imu_pitch_deg: f32,
    pub imu_roll_deg: f32,
    pub imu_yaw_deg: f32,
    pub font_ready: bool,
    pub gpu_hw: bool,
    pub gpu_chip_id: u16,
    pub gpu_last_build_us: u32,
    pub gpu_last_us: u32,
    pub gpu_last_pack_us: u32,
    pub disp_last_scan_us: u32,
    pub gpu_last_draws: u16,
    pub fps_x10: u16,
    pub frame_total_us: u32,
}

impl DiagTelemetry {
    const fn new() -> Self {
        Self {
            active_app: 0,
            power_state: 2,
            debug_hud: false,
            crown_pos: 0,
            battery_left_pct: 0,
            battery_right_pct: 0,
            battery_mv: 0,
            battery_valid: false,
            ble_connected: false,
            ble_ready: false,
            ble_status: "INIT",
            distance_mode: DistancePreset::Medium,
            temple_open: true,
            light_lux: 250,
            imu_pitch_deg: 0.0,
            imu_roll_deg: 0.0,
            imu_yaw_deg: 0.0,
            font_ready: false,
            gpu_hw: false,
            gpu_chip_id: 0,
            gpu_last_build_us: 0,
            gpu_last_us: 0,
            gpu_last_pack_us: 0,
            disp_last_scan_us: 0,
            gpu_last_draws: 0,
            fps_x10: 0,
            frame_total_us: 0,
        }
    }
}

impl DiagTelemetry {
    /// Minimum valid temple battery percentage across Left and Right MAX17335 fuel gauges.
    /// Returns `None` before the first valid hardware telemetry read (e.g. early boot).
    #[inline]
    pub const fn min_battery_pct(&self) -> Option<u8> {
        if !self.battery_valid {
            return None;
        }
        match (self.battery_left_pct, self.battery_right_pct) {
            (0, 0) => Some(0),
            (l, 0) => Some(l),
            (0, r) => Some(r),
            (l, r) => Some(if l < r { l } else { r }),
        }
    }
}

static DIAG_TELEMETRY: Mutex<RefCell<DiagTelemetry>> =
    Mutex::new(RefCell::new(DiagTelemetry::new()));

/// Update shared telemetry fields inside a short single-core critical section.
#[inline]
pub fn update_diag(f: impl FnOnce(&mut DiagTelemetry)) {
    critical_section::with(|cs| {
        let mut s = DIAG_TELEMETRY.borrow(cs).borrow_mut();
        f(&mut s);
    });
}

/// Snapshot shared telemetry for logging or BLE `0xF3` JSON formatting.
#[inline]
pub fn snapshot_diag() -> DiagTelemetry {
    critical_section::with(|cs| *DIAG_TELEMETRY.borrow(cs).borrow())
}

/// Convert wire `distance_preset` (`0 = Near`, `1 = Med`, `2 = Far`) to [`DistancePreset`].
#[inline]
pub const fn distance_preset_from_u8(preset: u8) -> DistancePreset {
    match preset {
        0 => DistancePreset::Near,
        2 => DistancePreset::Far,
        _ => DistancePreset::Medium,
    }
}
