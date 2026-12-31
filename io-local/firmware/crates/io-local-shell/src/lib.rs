#![cfg_attr(not(test), no_std)]
//! Core OS Shell, Window Manager, Input Router, and Power-Saving Director for io-local.
//!
//! Coordinates:
//! 1. **Three-State Power & Display State Machine** ([`PowerState`]: `Off` / `Glance` / `Active`)
//!    with restrained split-slide Glance entrance/exit (`-48 px` / `+48 px`, `EaseOutExpo`, `4.5 s`
//!    idle auto-sleep).
//! 2. **Global Nonlinear Page & Power Transition Director** ([`TransitionDirector`]) rendering
//!    both outgoing and incoming apps during `SpatialZoom` (`0.30 s`) and inverse shrink-back.
//! 3. **Hardware, Gesture, and Handoff Input Routing** ([`ShellInput`]): optical crown rotate/press/
//!    double-click/long-press charge ring (`0.85 s`), temple tap, unconditional `ShakeSleep`,
//!    `WakeGesture`, `NodConfirm`, `TempleFolded` hard power cut, and 3DoF `ImuMotion`.
//! 4. **Top-Layer Notification Toast Overlay** ([`ToastOverlay`]): minimal spring drop-in pill
//!    (`y: -58 -> 8`) without a Notification Center.
//! 5. **Inbound Protocol & Ear-Touch Handoff State Machine**: `SystemMessage`, `NotifyMessage`,
//!    `AppPayload`, and outbound [`ShellOutbound`] event queue.
//! 6. **Power-Saving Render Gate**: [`IoLocalShell::should_power_display`],
//!    [`IoLocalShell::needs_render`], and [`IoLocalShell::recommended_sleep_ms`].

mod alerts;
pub mod charge_ring;
pub mod mark;
pub mod power;
pub mod ring;
mod reading;
pub mod toast;
pub mod transition;

#[cfg(test)]
mod tests;

use core::fmt::Write as _;

use heapless::{String, Vec};
use io_local_anim::DefaultAnimBank;
use io_local_app_sdk::alarms::{Ringing, SNOOZE_S};
use io_local_app_sdk::{
    AppId, AppInput, AppRegistry, HoldUse, SettingDelta, ShellCmd, ShellCmdQueue, SystemSnapshot,
};
use io_local_protocol::{AppPayload, HostedReply, PrompterWhere};
use io_local_protocol::music::MusicControl;
use io_local_protocol::notify::{NotificationToast, NotifyMessage};
use io_local_protocol::system::{ClockSync, EyeFit, GlassesStatus, HandoffCmd, OwnSettings, SettingsSync, SystemMessage, WakeMode};
use io_local_ui::motion::{MotionInputs, MotionPolicy, Walk};
use io_local_ui::{
    DirtyTracker, HitTable, ImuPointer, RectF, RenderBackend, StateHasher, StereoPainter,
    TextAlign, VIEWPORT_CX, VIEWPORT_CY, VIEWPORT_H, VIEWPORT_W, VisualProps, depth, luma,
};

pub use charge_ring::{
    LONG_PRESS_DURATION_S, LONG_PRESS_MIN_SCREEN_SCALE, LongPressCharge, LongPressTarget,
};
pub use power::{
    DEFAULT_GLANCE_TIMEOUT_S, GLANCE_ENTER_DURATION_S, GLANCE_EXIT_DURATION_S,
    GLANCE_PROMOTE_EXIT_DURATION_S, GLANCE_SHAKE_EXIT_DURATION_S, GLANCE_SLIDE_OFFSET_PX,
    GlanceState, PowerState, notify_kind_icon,
};
pub use toast::{
    DEFAULT_TOAST_TTL_S, TOAST_H, TOAST_HIDDEN_Y, TOAST_ICON_PIXEL_PITCH, TOAST_LINE_STEP, TOAST_MAX_LINES,
    TOAST_TEXT_W, TOAST_VISIBLE_Y, TOAST_W, ToastLine, ToastOverlay, hold_s, own_card_toast, toast_height,
    wrap_toast_text, wrap_toast_window,
};
pub use transition::{
    CLOSE_APP_DURATION_S, OPEN_APP_DURATION_S, SHAKE_SLEEP_DURATION_S, SLEEP_COLLAPSE_DURATION_S,
    SWITCH_APP_DURATION_S, ShellTransitionMode, TransitionDirector, WAKE_ACTIVE_DURATION_S,
};

/// Fixed-capacity outbound event queue drained by `io-local-firmware` / `io-local-desktop-sim`.
pub type ShellOutboundQueue = Vec<ShellOutbound, 16>;

/// Hardware or system preference mutation emitted by `io-local-shell` for firmware hardware
/// drivers (micro-LED panel luminance, LCDC binocular convergence, IMU gesture thresholds)
/// and companion sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareSetting {
    Brightness(u8),
    DistancePreset(u8),
    WakeMode(WakeMode),
    ParallaxPct(u8),
    LightHome(bool),
    TapSensitivity(u8),
    WakeAngleDeg(u8),
    /// The two eyes' pictures set as the factory measured this pair, or by the fixed steps.
    FactoryDepth(bool),
    /// How far the crown is turned for one step, `0..=2`.
    CrownLevel(u8),
    /// How the two eyes' pictures are lined up. The rows are the picture's own to move; sideways
    /// is the display's.
    Eyes(EyeFit),
    /// Complete synchronized settings snapshot (e.g. after inbound `SettingsSync`).
    All(SettingsSync),
}

/// Global hardware, IMU gesture, and sensor inputs fed into [`IoLocalShell::handle_input`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShellInput {
    /// Optical crown rotated by signed detents (`< 0` prev/up, `> 0` next/down).
    CrownRotate(i16),
    /// The crown stood still before the [`Self::CrownRotate`] that follows: a new turn.
    CrownTurnBegins,
    /// Short crown press (wakes Glance -> Active, or confirms).
    CrownShortPress,
    /// A short press has just ended and another may follow: what can be taken back is done now,
    /// and what cannot as well, but in Settings, where a second press leaves: there that waits for
    /// [`Self::CrownPressSettled`]. ([`Self::CrownShortPress`] is the two in one.)
    CrownFirstPress,
    /// No second press followed the last [`Self::CrownFirstPress`].
    CrownPressSettled,
    /// Two quick presses: home from the app menu and from Settings. Everywhere else the second is a
    /// press like the first, or nothing: see `IoLocalShell::second_press`.
    CrownDoubleClick,
    /// Incremental crown hold update driving the `0.85 s` Long-Press Exit Charge Ring.
    CrownHoldProgress { holding: bool, dt_s: f32 },
    /// Edge-triggered start of a crown long press (advanced automatically by `tick(dt_s)`).
    CrownLongPressStart,
    /// Edge-triggered release of a crown long press (triggers spring rebound if early).
    CrownLongPressEnd,
    /// Temple side tap: wakes Glance -> Active, or routes to app.
    TempleTap,
    /// A tap so soon after the last that it is no [`Self::TempleTap`] of its own (one knock is often
    /// felt twice). It counts only as the second of the two that mark a moment ([`mark`]).
    TempleTapAgain,
    /// Unconditional head-shake sleep from ANY screen, app, or toast overlay.
    ShakeSleep,
    /// Head-up or head-down auto-wake gesture waking `Off` into `Glance`.
    WakeGesture,
    /// Contextual nod: acknowledges/dismisses visible Toast, else routes if `allow_nod_confirm`.
    NodConfirm,
    /// The head came up while an app that asked to be told is in front. Like any look, it keeps nothing on.
    GlanceUp,
    /// Hall sensor temple fold state (`true` = folded -> immediate hard power cut to `Off`).
    TempleFolded(bool),
    /// Continuous 3DoF head orientation and angular rates.
    ImuMotion {
        yaw_deg: f32,
        pitch_deg: f32,
        roll_deg: f32,
        yaw_rate_dps: f32,
        pitch_rate_dps: f32,
        dt_s: f32,
    },
}

/// Outbound commands & status events emitted by [`IoLocalShell`] for `io-local-firmware` /
/// `io-local-desktop-sim` to transmit over BLE or apply to hardware peripherals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellOutbound {
    /// User ended an active ear-touch handoff projection from the glasses
    /// (via Long-Press, CloseApp, ShakeSleep, or TempleFolded).
    HandoffEndedByGlasses,
    /// Forward a music playback control command to the companion phone.
    SendMusicControl(MusicControl),
    /// Tell the companion phone what the wearer did in the dashboard (`0xF2`, kind 7).
    SendDashboardAction(io_local_app_sdk::DashboardAction),
    /// Tell the companion phone about the hosted app (`0xF1`, app tag `0x04`).
    SendHosted(HostedReply),
    /// Tell the companion phone where the teleprompter is (`0xF1`, app tag `0x07`).
    SendPrompter(PrompterWhere),
    /// Press a button of one of the phone's notifications.
    PressNotification { uid: u32, positive: bool },
    /// Send a ready reply to whoever a notification is from (`ShellCmd::Reply`).
    Reply { uid: u32, index: u8, tag: u8 },
    /// Tell the companion phone of a moment the wearer marked (`0xF2`, kind 7, `mark`).
    SendMark(mark::Mark),
    /// The list of marks has changed: save it ([`IoLocalShell::marks`]).
    SaveMarks,
    /// Push updated live glasses telemetry to the companion phone (`0x0F`, tag `0x05`).
    PushGlassesStatus(GlassesStatus),
    /// Mirror locally modified settings back to the companion phone (`0x0F`, tag `0x03`).
    SyncSettings(SettingsSync),
    /// Answer the phone with the settings the glasses keep themselves (`0x0F`, tag `0x07`).
    TellOwnSettings(OwnSettings),
    /// Save how the two eyes' pictures are lined up.
    KeepEyes(EyeFit),
    /// The wearer answered the alarm that rings: it is over, or put off.
    AnswerAlarm { stop: bool },
    /// The rules for alerts, as they now are. Who sends it adds how far up the wearer looks.
    TellAlertRules(io_local_protocol::alerts::AlertRules),
    /// Apply a hardware / UX preference change to peripherals.
    ApplyHardwareSetting(HardwareSetting),
    /// Request safe rollback reboot into the stock Venus firmware partition.
    RequestStockRollback,
}

/// How long an open app stays on the display with nothing touched before the display turns off.
pub const ACTIVE_IDLE_SLEEP_S: f32 = 30.0;

/// How long the dashboard stays up after a look woke the display and nothing was touched.
pub const LOOK_SLEEP_S: f32 = 12.0;

/// How long apps that follow the head hold still after the display has come on.
const WAKE_HOLD_S: f32 = 0.24;

/// A first press is over by itself after this long, should word of it never come.
const FIRST_PRESS_STALE_MS: u32 = 1_500;

/// What the wearer can change with one press or a turn, as it was before a first press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeptSettings {
    sync: SettingsSync,
    look_around: bool,
    dwell_open: bool,
    motion_full: bool,
    factory_depth: bool,
    crown_level: u8,
}

/// What was done about a first press while a second may still follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FirstPress {
    /// Nothing yet: it cannot be taken back, and a second press here means something else.
    Waits,
    /// It put the display on.
    Woke,
    /// It put a banner away, or did what cannot be taken back.
    Stays,
    /// It acted: in which app, which was in front after it, and the settings before it.
    Acted { before: AppId, after: AppId, kept: KeptSettings },
}

/// Words of the graphics chip's command list (12,288 for one eye) that an app takes, until it
/// has been drawn once (by the number of `AppId`; 2 is not used); and at most, what is drawn over an app. `tests/room.rs` of the desktop
/// simulator holds these against the glasses' own encoder.
const APP_WORDS: [u16; AppId::PLACES] = [3_800, 6_500, 0, 6_500, 5_900, 6_500, 6_500, 6_500];
const TOAST_WORDS: u16 = 4_800;
const CHARGE_WORDS: u16 = 1_200;
const MIRROR_WORDS: u16 = 260;
/// The middle of the mark that says the picture is being mirrored: right of everything that the
/// apps and the dashboard's own corner of signs put at the top.
const MIRROR_MARK: (f32, f32) = (527.0, 12.0);
/// How often the phone is told again that the Navigation page is in front.
const MAP_AGAIN_MS: u32 = 20_000;
/// Where the last row of a full page begins: see `render_scene`.
const LAST_ROW_Y: f32 = 190.0;

/// Core io-local Shell, Window Manager, and Power-Saving Director.
pub struct IoLocalShell {
    power_state: PowerState,
    /// Seconds an app has been open with nothing touched; see [`ACTIVE_IDLE_SLEEP_S`].
    active_idle_s: f32,
    /// The app a look opens; see [`Self::set_look_opens`].
    look_opens: Option<AppId>,
    /// The app shown whenever the display comes on; see [`Self::set_home`].
    home: Option<AppId>,
    active_app: AppId,
    /// Tracks whether `AppRegistry::on_enter` has been delivered for `active_app`.
    app_entered: bool,
    /// How soon the open app wants its next tick, as of its last; see [`AppRegistry::look_in_ms`].
    look_in_ms: Option<u32>,
    /// When the phone was last told that the Navigation page is in front, or the driving screen,
    /// and which; see [`Self::tell_map`].
    map_told: (u32, u8),

    /// Words of the graphics chip's command list each app took when last drawn at rest.
    app_words: [u16; AppId::PLACES],
    /// During a change of page: whether the page left is drawn too. Decided once for each change.
    draw_left: Option<bool>,

    sys: SystemSnapshot,
    anim: DefaultAnimBank,
    dirty: DirtyTracker,

    glance: GlanceState,
    transitions: TransitionDirector,
    /// Seconds left of [`WAKE_HOLD_S`].
    wake_hold_s: f32,
    /// The press a second one may still follow, and when it came.
    first_press: Option<(FirstPress, u32)>,
    toast: ToastOverlay,
    charge_ring: LongPressCharge,
    /// Two taps that mark a moment, and the marks the phone does not have yet.
    tap_pair: mark::TapPair,
    marks: mark::MarkList,

    pointer: ImuPointer,
    app_hits: HitTable<32>,
    /// Cached hover target forwarded to `imu_pointer` apps via `AppInput::PointerHover`.
    last_app_hovered: Option<io_local_ui::WidgetId>,

    /// Most recent IMU yaw/pitch angles (degrees) for seamless pointer recentering.
    last_imu_yaw_deg: f32,
    last_imu_pitch_deg: f32,
    /// Whether the wearer is walking, for [`SystemSnapshot::motion`].
    walk: Walk,

    /// Companion phone screen & handoff pause tracking.
    phone_screen_on: bool,
    phone_rssi_dbm: i8,
    handoff_paused_by_phone: bool,
    handoff_app: Option<AppId>,

    /// Previously reported display power flag so we emit status when sleep exit finishes.
    last_display_powered: bool,
    /// Sub-second accumulator advancing `sys.second` / `sys.minute` / `sys.hour`.
    clock_frac_s: f32,
    /// The time of day is given by the host ([`Self::set_clock`]), not counted here.
    clock_given: bool,
    alarm: ring::AlarmPage,
    /// How the eyes' pictures were lined up, while others are tried in Settings.
    eyes_before: Option<EyeFit>,
    /// How the head is held while something shows that leaves by itself.
    reading: reading::Reading,
    /// `sys.now_ms` is given by the host's own clock, not counted from the ticks.
    now_given: bool,
    /// Whole elapsed uptime seconds accumulated across `tick()` and `advance_clock()`.
    uptime_secs: u64,

    outbound: ShellOutboundQueue,
}

impl Default for IoLocalShell {
    fn default() -> Self {
        Self::new()
    }
}

impl IoLocalShell {
    /// Construct a new [`IoLocalShell`] starting in low-power [`PowerState::Off`] on [`AppId::Hub`].
    ///
    /// Use [`Self::new_active`] or [`Self::new_glance`] if the host/firmware boots directly awake.
    pub fn new() -> Self {
        let mut dirty = DirtyTracker::with_intervals(16, 16, DirtyTracker::DEFAULT_IDLE_SLEEP_MS);
        // Start clean when display is off so zero redraws happen until woken.
        dirty.mark_rendered();
        Self {
            power_state: PowerState::Off,
            active_idle_s: 0.0,
            look_opens: None,
            home: None,
            active_app: AppId::Hub,
            app_entered: false,
            look_in_ms: None,
            map_told: (0, 0),
            app_words: APP_WORDS,
            draw_left: None,
            sys: SystemSnapshot::default(),
            anim: DefaultAnimBank::new(),
            dirty,
            glance: GlanceState::new(),
            transitions: TransitionDirector::new(),
            wake_hold_s: 0.0,
            first_press: None,
            toast: ToastOverlay::new(),
            charge_ring: LongPressCharge::new(),
            tap_pair: mark::TapPair::new(),
            marks: mark::MarkList::new(),
            pointer: ImuPointer::new(),
            app_hits: HitTable::new(),
            last_app_hovered: None,
            last_imu_yaw_deg: 0.0,
            last_imu_pitch_deg: 0.0,
            walk: Walk::new(),
            phone_screen_on: false,
            phone_rssi_dbm: 0,
            handoff_paused_by_phone: false,
            handoff_app: None,
            last_display_powered: false,
            clock_frac_s: 0.0,
            clock_given: false,
            alarm: ring::AlarmPage::new(),
            eyes_before: None,
            reading: reading::Reading::default(),
            now_given: false,
            uptime_secs: 0,
            outbound: Vec::new(),
        }
    }

    /// Construct a new [`IoLocalShell`] booted directly into [`PowerState::Active`] on [`AppId::Hub`].
    pub fn new_active(registry: &mut impl AppRegistry) -> Self {
        let mut shell = Self::new();
        shell.wake_to_active(registry);
        shell
    }

    /// Construct a new [`IoLocalShell`] woken into [`PowerState::Glance`] with split-slide entrance.
    pub fn new_glance() -> Self {
        let mut shell = Self::new();
        shell.wake_to_glance();
        shell
    }

    // ========================================================================
    // Read-only & Mutable Accessors
    // ========================================================================

    /// Current logical [`PowerState`] (`Off`, `Glance`, or `Active`).
    #[inline]
    pub const fn power_state(&self) -> PowerState {
        self.power_state
    }

    /// Currently selected foreground [`AppId`].
    #[inline]
    pub const fn active_app(&self) -> AppId {
        self.active_app
    }

    /// Read-only view of the current [`SystemSnapshot`].
    #[inline]
    pub const fn system(&self) -> &SystemSnapshot {
        &self.sys
    }

    /// The host's own clock, in milliseconds, for apps that measure short times between inputs.
    /// Given before each input and each tick; never given, it is counted from the ticks.
    #[inline]
    pub fn set_now_ms(&mut self, now_ms: u32) {
        self.now_given = true;
        self.sys.now_ms = now_ms;
    }

    /// The time of day, from a host that keeps it; `None` while it is not known. Given before
    /// each tick: nothing is counted here then. `ms`: thousandths of the second it is in.
    pub fn set_clock(&mut self, time: Option<ClockSync>, ms: u16) {
        self.clock_given = true;
        self.sys.clock_known = time.is_some();
        let nothing = ClockSync { year: 0, month: 0, day: 0, weekday: 0, hour: 0, minute: 0, second: 0 };
        self.put_clock(&time.unwrap_or(nothing), ms);
        if self.sys.clock_known {
            self.time_is_known();
        }
    }

    /// Moments marked before the time was known get their right time now.
    fn time_is_known(&mut self) {
        if self.marks.clock_was_set(&self.sys) {
            self.push_outbound(ShellOutbound::SaveMarks);
        }
    }

    fn put_clock(&mut self, c: &ClockSync, ms: u16) {
        self.sys.year = c.year;
        self.sys.month = c.month;
        self.sys.day = c.day;
        self.sys.weekday = c.weekday;
        self.sys.hour = c.hour;
        self.sys.minute = c.minute;
        self.sys.second = c.second;
        self.clock_frac_s = ms as f32 * 1e-3;
    }

    /// The alarms, from the host before each tick: what rings now, the next within a day and
    /// one that was missed (both in minutes after midnight).
    pub fn set_alarms(&mut self, rings: Option<Ringing>, next: Option<u16>, missed: Option<u16>) {
        (self.sys.alarm_next, self.sys.alarm_missed) = (next, missed);
        if self.alarm.set(rings, self.sys.now_ms) {
            // A hold or a first press under way was for the page below.
            self.charge_ring.cancel_immediate();
            self.first_press = None;
            self.dirty.reset();
        }
    }

    pub fn alarm_is_up(&self) -> bool {
        self.alarm.is_up()
    }

    /// Mutable access to [`SystemSnapshot`] (e.g. firmware updating battery/ALS/BLE/font telemetry).
    ///
    /// Automatically marks the dirty tracker to re-hash on the next render check.
    #[inline]
    pub fn system_mut(&mut self) -> &mut SystemSnapshot {
        &mut self.sys
    }

    /// Read-only access to the Glance state machine.
    #[inline]
    pub const fn glance(&self) -> &GlanceState {
        &self.glance
    }

    /// Mutable access to Glance settings (e.g. custom timeout).
    #[inline]
    pub fn glance_mut(&mut self) -> &mut GlanceState {
        &mut self.glance
    }

    /// Read-only access to the global nonlinear [`TransitionDirector`].
    #[inline]
    pub const fn transitions(&self) -> &TransitionDirector {
        &self.transitions
    }

    /// Read-only access to the Top-Layer [`ToastOverlay`].
    #[inline]
    pub const fn toast(&self) -> &ToastOverlay {
        &self.toast
    }

    /// Read-only access to the Long-Press Exit [`LongPressCharge`] controller.
    #[inline]
    pub const fn charge_ring(&self) -> &LongPressCharge {
        &self.charge_ring
    }

    /// Read-only access to the subpixel radial [`ImuPointer`].
    #[inline]
    pub const fn pointer(&self) -> &ImuPointer {
        &self.pointer
    }

    /// Read-only access to the retained [`DefaultAnimBank`].
    #[inline]
    pub const fn anim_bank(&self) -> &DefaultAnimBank {
        &self.anim
    }

    /// Read-only access to the underlying [`DirtyTracker`].
    #[inline]
    pub const fn dirty_tracker(&self) -> &DirtyTracker {
        &self.dirty
    }

    /// Returns `true` when an ear-touch handoff projection is currently paused because the
    /// companion phone screen was turned on (`HandoffCmd::PauseByPhoneWake`).
    #[inline]
    pub const fn is_handoff_paused(&self) -> bool {
        self.handoff_paused_by_phone
    }

    /// The application currently owned by an active or paused handoff session, if any.
    #[inline]
    pub const fn handoff_app(&self) -> Option<AppId> {
        self.handoff_app
    }

    /// Latest known companion phone screen state (`PhoneState.screen_on`).
    #[inline]
    pub const fn phone_screen_on(&self) -> bool {
        self.phone_screen_on
    }

    /// Latest known companion phone RSSI in dBm.
    #[inline]
    pub const fn phone_rssi_dbm(&self) -> i8 {
        self.phone_rssi_dbm
    }

    /// Total shell uptime in whole seconds advanced via [`Self::tick`] and [`Self::advance_clock`].
    #[inline]
    pub const fn uptime_secs(&self) -> u64 {
        self.uptime_secs
    }

    /// Clear unread notification counters & Glance unread icons.
    pub fn clear_unread(&mut self) {
        self.sys.unread_count = 0;
        self.dirty.mark_dirty();
    }

    /// Snapshot current settings as a wire-ready [`SettingsSync`].
    #[inline]
    pub const fn settings_sync(&self) -> SettingsSync {
        SettingsSync {
            wake_mode: self.sys.wake_mode,
            distance_preset: self.sys.distance_preset,
            brightness: self.sys.brightness,
            parallax_pct: self.sys.parallax_pct,
            light_home: self.sys.light_home,
            tap_sensitivity: self.sys.tap_sensitivity,
            wake_angle_deg: self.sys.wake_angle_deg,
            debug_hud: self.sys.debug_hud,
            captions_enabled: self.sys.captions_enabled,
            translation_enabled: self.sys.translation_enabled,
            picture_row: self.sys.picture_row,
            brightness_fixed: self.sys.brightness_fixed,
        }
    }

    /// Build a live wire-ready [`GlassesStatus`] report.
    #[inline]
    pub fn glasses_status(&self) -> GlassesStatus {
        GlassesStatus {
            screen_on: self.should_power_display(),
            active_app: self.active_app.as_u8(),
            bat_left: self.sys.battery_left_pct,
            bat_right: self.sys.battery_right_pct,
            worn: self.sys.temple_open,
            handoff_active: self.sys.handoff_active,
            fps_x10: self.sys.fps_x10,
        }
    }

    /// Inspect queued outbound events without removing them.
    #[inline]
    pub fn outbound_events(&self) -> &[ShellOutbound] {
        self.outbound.as_slice()
    }

    /// Drain all queued [`ShellOutbound`] events for `io-local-firmware` / `io-local-desktop-sim`.
    pub fn drain_outbound(&mut self) -> ShellOutboundQueue {
        let mut out = Vec::new();
        for ev in self.outbound.iter() {
            let _ = out.push(*ev);
        }
        self.outbound.clear();
        out
    }

    /// Pop the oldest queued [`ShellOutbound`] event, if any.
    pub fn pop_outbound(&mut self) -> Option<ShellOutbound> {
        if self.outbound.is_empty() {
            None
        } else {
            Some(self.outbound.remove(0))
        }
    }

    // ========================================================================
    // Explicit Power & Navigation Helpers
    // ========================================================================

    /// Wake from `Off` (or restart Glance timer) into [`PowerState::Glance`] with split-slide.
    pub fn wake_to_glance(&mut self) {
        if !self.sys.temple_open {
            return;
        }
        match self.power_state {
            PowerState::Off => {
                self.power_state = PowerState::Glance;
                self.transitions.finish_immediate();
                self.glance.start_enter();
                self.dirty.reset();
                self.emit_status();
            }
            PowerState::Glance => {
                self.glance.reset_idle_timer();
                self.dirty.mark_dirty();
            }
            PowerState::Active => {}
        }
    }

    /// Wake or promote from `Off` / `Glance` smoothly into [`PowerState::Active`].
    pub fn wake_to_active(&mut self, registry: &mut impl AppRegistry) {
        if !self.sys.temple_open {
            return;
        }
        if self.power_state == PowerState::Active {
            return;
        }
        if let Some(home) = self.home {
            // Waking always lands on the home app, whatever was open when the display went off:
            // and on its first screen, whichever of its pages that was.
            self.active_idle_s = 0.0;
            self.open_app_internal(home, (VIEWPORT_CX, VIEWPORT_CY), registry);
            let mut cmds = ShellCmdQueue::new();
            if registry.go_home(home, &self.sys, &mut cmds) {
                self.process_app_cmds(cmds, registry);
            }
            return;
        }
        let was_glance = self.power_state == PowerState::Glance;
        self.power_state = PowerState::Active;
        self.active_idle_s = 0.0;
        if was_glance || self.glance.is_visible() {
            self.glance.start_exit_to_active();
        } else {
            self.glance.hide_immediate();
        }
        if !self.app_entered {
            registry.on_enter(self.active_app, &self.sys);
            self.app_entered = true;
        }
        self.wake_transition(self.active_app, !was_glance);
        self.sync_pointer_for_current_state(registry);
        self.dirty.reset();
        self.emit_status();
    }

    /// Enter [`PowerState::Off`] with smooth optical collapse (or brisk shake-damped collapse).
    pub fn sleep(&mut self, shaken: bool) {
        let prev = self.power_state;
        let start_scale = self.charge_ring.screen_scale();
        self.first_press = None;

        self.charge_ring.cancel_immediate();
        self.pointer.set_enabled(false);

        if shaken {
            // ShakeSleep unconditionally ends active handoff and clears toast.
            self.end_handoff_if_active();
            self.toast.clear_immediate();
        }

        self.power_state = PowerState::Off;
        match prev {
            PowerState::Active => {
                self.glance.hide_immediate();
                self.transitions.start_sleep_collapse_from_scale(
                    self.active_app,
                    shaken,
                    start_scale,
                );
            }
            PowerState::Glance => {
                self.transitions.finish_immediate();
                self.glance.start_exit_to_sleep(shaken);
            }
            PowerState::Off => {
                if shaken {
                    // Ensure any residual transition finishes briskly.
                    self.glance.start_exit_to_sleep(true);
                }
            }
        }
        self.dirty.mark_dirty();
        self.emit_status();
    }

    /// Hard power cut into [`PowerState::Off`] with zero exit animations (e.g., temples folded).
    pub fn sleep_immediate(&mut self) {
        self.end_handoff_if_active();
        self.first_press = None;
        self.power_state = PowerState::Off;
        self.glance.hide_immediate();
        self.transitions.finish_immediate();
        self.toast.clear_immediate();
        self.charge_ring.cancel_immediate();
        self.pointer.set_enabled(false);
        self.last_display_powered = false;
        self.emit_status();
    }

    /// Convenience helper for desktop simulator mouse input or deterministic pointer tests:
    /// drives [`ImuPointer`] directly with screen coordinates `(x, y)` against active hit targets.
    pub fn set_pointer_screen_pos(
        &mut self,
        x: f32,
        y: f32,
        dt_s: f32,
    ) -> Option<io_local_ui::WidgetId> {
        if !self.pointer.enabled {
            return None;
        }
        self.pointer.update_with_raw_pos(x, y, dt_s, &self.app_hits)
    }

    // ========================================================================
    // Input Routing (`ShellInput`)
    // ========================================================================

    /// Route a global hardware, gesture, or sensor [`ShellInput`] through the OS Shell.
    pub fn handle_input(&mut self, input: ShellInput, registry: &mut impl AppRegistry) {
        if matches!(input, ShellInput::CrownTurnBegins) {
            self.sys.crown_new_turn = true;
            return;
        }
        let before = (self.power_state == PowerState::Active).then_some(self.active_app);
        let idle_s = self.active_idle_s;
        self.take_input(input, registry);
        if matches!(input, ShellInput::CrownRotate(delta) if delta != 0) {
            self.sys.crown_moved_ms = Some(self.sys.now_ms);
            self.sys.crown_new_turn = false;
        }
        self.mark_input(input, before, idle_s, registry);
    }

    fn take_input(&mut self, input: ShellInput, registry: &mut impl AppRegistry) {
        // 1. Hall sensor temple fold has absolute highest priority.
        if let ShellInput::TempleFolded(folded) = input {
            self.sys.temple_open = !folded;
            if folded {
                self.sleep_immediate();
            } else {
                self.emit_status();
            }
            return;
        }

        // Ignore all interaction inputs while temples are folded in case/pocket.
        if !self.sys.temple_open {
            return;
        }

        // An alarm that rings has every input; and the movement that answers it, to its end.
        let taken = self.alarm.take(input, self.sys.now_ms);
        if taken != ring::Taken::No {
            // Nor is what answers it the first of two taps that mark a moment.
            self.tap_pair.disturb(self.sys.now_ms, mark::CROWN_QUIET_MS);
        }
        match taken {
            ring::Taken::No => {}
            ring::Taken::Swallowed => return,
            answer => {
                self.answer_alarm(answer == ring::Taken::Stop);
                return;
            }
        }

        // Anything the wearer does on purpose keeps the display on for another while. A look
        // does not: the gesture is reported again and again while the head stays up, and so are
        // crown updates that say nothing is held.
        if matches!(
            input,
            ShellInput::CrownRotate(_)
                | ShellInput::CrownShortPress
                | ShellInput::CrownFirstPress
                | ShellInput::CrownDoubleClick
                | ShellInput::CrownLongPressStart
                | ShellInput::CrownHoldProgress { holding: true, .. }
                | ShellInput::TempleTap
                | ShellInput::NodConfirm
        ) {
            self.active_idle_s = 0.0;
            self.reading.look_extra_s = 0.0;
        }

        // 2. ShakeSleep unconditionally sleeps from ANY screen, app, or Toast!
        //    The one exception is an app that is being followed (a translation, a route, speech
        //    being taken down): turning to look from one person to another reads as a shake, and
        //    the display must not go dark in the middle of what someone is saying.
        if matches!(input, ShellInput::ShakeSleep) {
            if self.power_state == PowerState::Active && registry.stays_awake(self.active_app) {
                return;
            }
            self.sleep(true);
            return;
        }

        // 3. While actively holding the crown for the Long-Press Exit Charge Ring (including
        //    after the action has fired until the button is released), consume stray discrete
        //    inputs so they never trigger clicks/taps/rotations on the current or target screen.
        if self.charge_ring.is_holding()
            && matches!(
                input,
                ShellInput::CrownRotate(_)
                    | ShellInput::CrownShortPress
                    | ShellInput::CrownFirstPress
                    | ShellInput::CrownDoubleClick
                    | ShellInput::TempleTap
                    | ShellInput::NodConfirm
            )
        {
            return;
        }

        // The crown pressed again and held means what holding it means on what was in front
        // before the first of the two.
        if matches!(input, ShellInput::CrownLongPressStart | ShellInput::CrownHoldProgress { holding: true, .. })
            && !self.charge_ring.is_holding()
        {
            self.take_back_first_press(registry);
        }

        match input {
            ShellInput::CrownFirstPress => self.first_press(registry),

            ShellInput::CrownPressSettled => {
                if let Some((FirstPress::Waits, _)) = self.first_press.take() {
                    self.take_input(ShellInput::CrownShortPress, registry);
                }
            }

            // Pressing the crown jolts the glasses, which can be felt as a tap. It must not act
            // on what the press has only now opened.
            ShellInput::TempleTap if self.pending_first_press().is_some() => {}

            ShellInput::WakeGesture => {
                // A look brings the dashboard straight up, with nothing to press, and for a
                // shorter while than a touch does. Looking again while it is up keeps it up.
                if self.sys.wake_mode == WakeMode::Off {
                } else if let Some(app) = self.look_opens {
                    if self.power_state != PowerState::Active {
                        self.open_app_internal(app, (VIEWPORT_CX, VIEWPORT_CY), registry);
                        self.active_idle_s = self.idle_after_look_s();
                        self.reading.look_extra_s = hold_s(ACTIVE_IDLE_SLEEP_S - self.active_idle_s);
                    }
                } else {
                    self.wake_to_glance();
                }
            }

            // Turned while a banner shows: that is what is being read. It stays for its time
            // again, and a long message moves on. Not over the teleprompter, whose lines are
            // being read aloud.
            ShellInput::CrownRotate(delta)
                if delta != 0
                    && self.toast.is_to_read()
                    && !(self.active_app == AppId::Prompter && self.power_state == PowerState::Active) =>
            {
                // Read to its end: that notification, with what can be done about it.
                if let Some(banner) = self.banner_turned(delta) {
                    self.toast.acknowledge();
                    self.sys.unread_count = self.sys.unread_count.saturating_sub(1);
                    return self.open_dashboard(io_local_app_sdk::DashboardView::Notice(banner), registry);
                }
                self.toast.turned(delta);
                self.banner_came();
                self.dirty.mark_dirty();
            }

            ShellInput::CrownRotate(delta) => {
                if delta == 0 {
                    return;
                }
                match self.power_state {
                    PowerState::Off | PowerState::Glance => {
                        self.wake_to_active(registry);
                    }
                    PowerState::Active => {
                        if self.pointer.enabled
                            && registry.capabilities(self.active_app).imu_pointer
                        {
                            let hovered = self.pointer.hovered();
                            if hovered != self.last_app_hovered {
                                self.last_app_hovered = hovered;
                                self.route_app_input(AppInput::PointerHover(hovered), registry);
                            }
                        }
                        let mut cmds = ShellCmdQueue::new();
                        registry.on_input(
                            self.active_app,
                            AppInput::CrownRotate(delta),
                            &self.sys,
                            &mut self.anim,
                            &mut cmds,
                        );
                        self.process_app_cmds(cmds, registry);
                    }
                }
            }

            // A press puts away the banner that shows, the glasses' own or a notification of the
            // phone, and does nothing else. The notification stays in the list.
            ShellInput::CrownShortPress if self.toast.is_presenting() => {
                // As with a nod: a notification put away is read.
                let own = self.own_toast_presenting();
                if self.toast.acknowledge().is_some() && !own {
                    self.sys.unread_count = self.sys.unread_count.saturating_sub(1);
                }
                self.dirty.mark_dirty();
            }

            ShellInput::CrownShortPress => match self.power_state {
                PowerState::Off | PowerState::Glance => {
                    self.wake_to_active(registry);
                }
                PowerState::Active => {
                    if self.pointer.enabled
                        && let Some(wid) = self.pointer.hovered()
                    {
                        self.route_app_input(AppInput::PointerClick(wid), registry);
                    } else {
                        self.route_app_input(AppInput::CrownPress, registry);
                    }
                }
            },

            ShellInput::CrownDoubleClick => self.second_press(registry),

            ShellInput::CrownHoldProgress { holding, dt_s } => {
                if self.power_state == PowerState::Off && !self.charge_ring.is_visible() {
                    return;
                }
                let triggered = self.charge_ring.update_hold_progress(holding, dt_s);
                if triggered {
                    self.execute_long_press_action(registry);
                }
            }

            ShellInput::CrownLongPressStart => {
                if self.power_state != PowerState::Off {
                    self.charge_ring.begin_hold();
                    self.dirty.mark_dirty();
                }
            }

            ShellInput::CrownLongPressEnd => {
                self.charge_ring.end_hold();
                self.dirty.mark_dirty();
            }

            ShellInput::TempleTap => match self.power_state {
                PowerState::Off | PowerState::Glance => {
                    self.wake_to_active(registry);
                }
                PowerState::Active => {
                    if self.pointer.enabled
                        && let Some(wid) = self.pointer.hovered()
                    {
                        self.route_app_input(AppInput::PointerClick(wid), registry);
                    } else {
                        self.route_app_input(AppInput::TempleTap, registry);
                    }
                }
            },

            ShellInput::NodConfirm => {
                if self.toast.is_presenting() {
                    let own = self.own_toast_presenting();
                    if self.toast.acknowledge().is_some() {
                        if !own {
                            self.sys.unread_count = self.sys.unread_count.saturating_sub(1);
                        }
                        self.dirty.mark_dirty();
                    }
                } else if self.power_state == PowerState::Active
                    && registry.capabilities(self.active_app).allow_nod_confirm
                {
                    self.route_app_input(AppInput::NodConfirm, registry);
                }
            }

            ShellInput::GlanceUp => {
                if self.power_state == PowerState::Active {
                    self.route_app_input(AppInput::GlanceUp, registry);
                }
            }

            ShellInput::ImuMotion {
                yaw_deg,
                pitch_deg,
                roll_deg,
                yaw_rate_dps,
                pitch_rate_dps,
                dt_s,
            } => {
                if yaw_deg.is_finite() {
                    self.last_imu_yaw_deg = yaw_deg;
                    self.sys.imu_yaw_x10 =
                        io_local_anim::clamp(libm::roundf(yaw_deg * 10.0), -3600.0, 3600.0) as i16;
                }
                if pitch_deg.is_finite() {
                    self.last_imu_pitch_deg = pitch_deg;
                    self.sys.imu_pitch_x10 =
                        io_local_anim::clamp(libm::roundf(pitch_deg * 10.0), -1800.0, 1800.0) as i16;
                }
                self.walk.motion(pitch_rate_dps);
                if self.power_state != PowerState::Active {
                    return;
                }

                let caps = registry.capabilities(self.active_app);
                if caps.imu_pointer {
                    if !self.pointer.enabled {
                        self.pointer.set_enabled(true);
                        self.pointer
                            .recenter(self.last_imu_yaw_deg, self.last_imu_pitch_deg);
                    }
                    self.pointer
                        .update_from_imu(yaw_deg, pitch_deg, dt_s, &self.app_hits);
                    let hovered = self.pointer.hovered();
                    if hovered != self.last_app_hovered {
                        self.last_app_hovered = hovered;
                        self.route_app_input(AppInput::PointerHover(hovered), registry);
                    }
                }
                if caps.uses_imu_spatial {
                    self.route_app_input(
                        AppInput::ImuMotion {
                            yaw_deg,
                            pitch_deg,
                            roll_deg,
                            yaw_rate_dps,
                            pitch_rate_dps,
                            dt_s,
                        },
                        registry,
                    );
                }
            }

            ShellInput::TempleFolded(_) | ShellInput::ShakeSleep | ShellInput::TempleTapAgain | ShellInput::CrownTurnBegins => {}
        }
    }

    fn answer_alarm(&mut self, stop: bool) {
        self.push_outbound(ShellOutbound::AnswerAlarm { stop });
        self.dirty.mark_dirty();
        if stop {
            return;
        }
        // Said, since the page is gone: when it rings again.
        let mut words = String::<24>::new();
        let _ = words.push_str("Again at ");
        ring::time_words(self.sys.hour as u16 * 60 + self.sys.minute as u16 + (SNOOZE_S / 60) as u16, &mut words);
        self.push_notification_toast(toast::own_card_toast("Alarm", &words, 2_500));
    }

    // ========================================================================
    // Marking a moment (`mark`)
    // ========================================================================

    /// The marks the phone does not have yet.
    pub fn marks(&self) -> &mark::MarkList {
        &self.marks
    }

    /// The marks saved before the glasses started.
    pub fn load_marks(&mut self, saved: &[u8]) {
        self.marks.load(saved);
    }

    /// The phone has the mark by this name: it is let go, and the next is sent.
    pub fn mark_taken(&mut self, at: u32) {
        if self.marks.taken(at) {
            self.push_outbound(ShellOutbound::SaveMarks);
            self.send_mark();
        }
    }

    /// One at a time, the oldest first. A phone that never answers is not sent it over and over.
    fn send_mark(&mut self) {
        if let Some(mark) = self.marks.next(&self.sys) {
            self.push_outbound(ShellOutbound::SendMark(mark));
        }
    }

    /// Looks at an input that has been acted on, for the two taps that mark a moment.
    /// How things stood before it: `before`, the app that was shown, if the display was on; `idle_s`,
    /// how long nothing had been touched.
    fn mark_input(&mut self, input: ShellInput, before: Option<AppId>, idle_s: f32, registry: &impl AppRegistry) {
        let now = self.sys.now_ms;
        match input {
            ShellInput::TempleTap | ShellInput::TempleTapAgain => {
                let may = self.sys.temple_open
                    && self.power_state == PowerState::Active
                    && !self.charge_ring.is_holding()
                    // A tap that has opened the dashboard from another app meant that.
                    && before.is_none_or(|app| app == self.active_app)
                    && registry.takes_mark(self.active_app);
                self.tap_pair.tap(now, may, before.is_none(), idle_s);
            }
            ShellInput::CrownRotate(0) | ShellInput::CrownHoldProgress { holding: false, .. } => {}
            ShellInput::CrownRotate(_)
            | ShellInput::CrownShortPress
            | ShellInput::CrownFirstPress
            | ShellInput::CrownDoubleClick
            | ShellInput::CrownHoldProgress { .. }
            | ShellInput::CrownLongPressStart
            | ShellInput::CrownLongPressEnd => self.tap_pair.disturb(now, mark::CROWN_QUIET_MS),
            ShellInput::TempleFolded(_) => self.tap_pair.disturb(now, mark::OPENED_QUIET_MS),
            ShellInput::ShakeSleep => self.tap_pair.cancel(),
            ShellInput::CrownTurnBegins | ShellInput::CrownPressSettled | ShellInput::WakeGesture | ShellInput::NodConfirm | ShellInput::GlanceUp | ShellInput::ImuMotion { .. } => {}
        }
    }

    /// Keeps the moment of the first tap and says so for two seconds, with the display on no
    /// longer than that: if the taps woke it, it is dark again under the banner.
    fn mark_moment(&mut self, pair: mark::Pair) {
        let kept = self.marks.add(&self.sys, pair.at_ms);
        let ago_s = self.sys.now_ms.wrapping_sub(pair.at_ms) / 1_000;
        let minute = (mark::clock_seconds(&self.sys).saturating_sub(ago_s) / 60) % 1_440;
        let mut words = String::<32>::new();
        let _ = if kept {
            if self.sys.clock_known {
                write!(words, "Marked {:02}:{:02}", minute / 60, minute % 60)
            } else {
                // Its time is put right as soon as the glasses know it.
                words.push_str("Marked").map_err(|_| core::fmt::Error)
            }
        } else {
            words.push_str("Not marked: the list is full").map_err(|_| core::fmt::Error)
        };
        if kept {
            self.push_outbound(ShellOutbound::SaveMarks);
            self.send_mark();
        }
        if self.power_state == PowerState::Active {
            if pair.woke {
                self.sleep(false);
                self.transitions.finish_immediate();
            } else {
                self.active_idle_s = pair.idle_s + self.sys.now_ms.wrapping_sub(pair.at_ms) as f32 * 0.001;
            }
        }
        self.push_notification_toast(toast::own_card_toast("Moment", &words, mark::MARK_TOAST_MS));
    }

    fn pending_first_press(&self) -> Option<FirstPress> {
        self.first_press.filter(|(_, at)| self.sys.now_ms.wrapping_sub(*at) < FIRST_PRESS_STALE_MS).map(|(first, _)| first)
    }

    fn kept_settings(&self) -> KeptSettings {
        KeptSettings {
            sync: self.settings_sync(),
            look_around: self.sys.look_around,
            dwell_open: self.sys.dwell_open,
            motion_full: self.sys.motion_full,
            factory_depth: self.sys.factory_depth,
            crown_level: self.sys.crown_level,
        }
    }

    /// In the app menu and in Settings two quick presses are the way back home. (With no home app
    /// the menu is the bottom of everything.)
    fn double_is_home(&self) -> bool {
        self.power_state == PowerState::Active && self.home.is_some() && matches!(self.active_app, AppId::Hub | AppId::Settings)
    }

    /// Whether a press now would do what cannot be taken back.
    fn press_stays(&self, registry: &impl AppRegistry) -> bool {
        (self.pointer.enabled && self.pointer.hovered().is_some()) || registry.press_stays(self.active_app, &self.sys)
    }

    /// A press another may follow. It acts now, unless a second press would mean something else
    /// here and what this one does cannot be taken back.
    fn first_press(&mut self, registry: &mut impl AppRegistry) {
        self.first_press = None;
        let woke = self.power_state != PowerState::Active;
        let banner = self.toast.is_presenting();
        let stays = banner || self.press_stays(registry);
        let (before, kept) = (self.active_app, self.kept_settings());
        let first = if !woke && !banner && stays && self.double_is_home() {
            FirstPress::Waits
        } else {
            self.take_input(ShellInput::CrownShortPress, registry);
            if woke && !banner {
                FirstPress::Woke
            } else if stays {
                FirstPress::Stays
            } else {
                FirstPress::Acted { before, after: self.active_app, kept }
            }
        };
        self.first_press = Some((first, self.sys.now_ms));
    }

    /// The second of two quick presses. In the app menu and in Settings what the first did is taken
    /// back, and the two together go home. Everywhere else it is one more press, but only where
    /// neither does anything lasting: two quick presses never send a thing twice, tick off two
    /// to-dos, or answer what the first has only now opened.
    fn second_press(&mut self, registry: &mut impl AppRegistry) {
        let first = self.pending_first_press();
        match first {
            Some(FirstPress::Woke) => self.first_press = None,
            Some(FirstPress::Acted { before, after, .. }) if !(self.home.is_some() && matches!(before, AppId::Hub | AppId::Settings)) => {
                self.first_press = None;
                // Nor does it answer a banner that came between the two.
                let open = self.power_state == PowerState::Active && self.active_app == after && !self.toast.is_presenting();
                if open && !self.press_stays(registry) {
                    self.take_input(ShellInput::CrownShortPress, registry);
                }
            }
            _ => {
                self.take_back_first_press(registry);
                if self.power_state != PowerState::Active {
                    self.wake_to_active(registry);
                } else if self.double_is_home() {
                    self.close_to_hub_internal(registry);
                }
            }
        }
    }

    /// Put back what the first of two presses did. Nothing is put back when something else has
    /// come to the front in the meantime.
    fn take_back_first_press(&mut self, registry: &mut impl AppRegistry) {
        let first = self.pending_first_press();
        self.first_press = None;
        let Some(FirstPress::Acted { before, after, kept }) = first else {
            return;
        };
        if self.power_state != PowerState::Active || self.active_app != after {
            return;
        }
        self.restore_settings(kept);
        if after != before {
            self.open_app_internal(before, (VIEWPORT_CX, VIEWPORT_CY), registry);
            self.transitions.finish_immediate();
        } else {
            registry.undo_press(before);
        }
        self.dirty.mark_dirty();
    }

    fn restore_settings(&mut self, kept: KeptSettings) {
        if self.kept_settings() == kept {
            return;
        }
        let (factory_depth, crown_level) = (self.sys.factory_depth, self.sys.crown_level);
        self.sys.look_around = kept.look_around;
        self.sys.dwell_open = kept.dwell_open;
        self.sys.motion_full = kept.motion_full;
        self.sys.factory_depth = kept.factory_depth;
        self.sys.crown_level = kept.crown_level;
        if factory_depth != kept.factory_depth {
            self.push_outbound(ShellOutbound::ApplyHardwareSetting(HardwareSetting::FactoryDepth(kept.factory_depth)));
        }
        if crown_level != kept.crown_level {
            self.push_outbound(ShellOutbound::ApplyHardwareSetting(HardwareSetting::CrownLevel(kept.crown_level)));
        }
        if self.settings_sync() != kept.sync {
            self.sys.wake_mode = kept.sync.wake_mode;
            self.sys.distance_preset = kept.sync.distance_preset;
            self.sys.brightness = kept.sync.brightness;
            self.sys.brightness_fixed = kept.sync.brightness_fixed;
            self.sys.parallax_pct = kept.sync.parallax_pct;
            self.sys.light_home = kept.sync.light_home;
            self.sys.tap_sensitivity = kept.sync.tap_sensitivity;
            self.sys.wake_angle_deg = kept.sync.wake_angle_deg;
            self.sys.debug_hud = kept.sync.debug_hud;
            self.push_outbound(ShellOutbound::ApplyHardwareSetting(HardwareSetting::All(kept.sync)));
        }
        self.push_outbound(ShellOutbound::SyncSettings(self.settings_sync()));
    }

    // ========================================================================
    // Inbound Protocol Handling (`0x0F`, `0x15`, `0xF1`)
    // ========================================================================

    /// Process an inbound `CHANNEL_SYSTEM` (`0x0F`) [`SystemMessage`].
    pub fn on_system_message(&mut self, msg: SystemMessage, registry: &mut impl AppRegistry) {
        match msg {
            SystemMessage::ClockSync(c) => {
                self.sys.clock_known = true;
                self.put_clock(&c, 0);
                self.time_is_known();
            }
            // The host's: it keeps the time and the alarms, and hands both over before each tick.
            SystemMessage::TimeSync(_) | SystemMessage::Alarms(_) => {}
            SystemMessage::PhoneState(p) => {
                self.sys.phone_battery_pct = p.battery_pct.min(100);
                self.sys.phone_charging = p.charging;
                self.sys.ble_connected = true;
                self.phone_screen_on = p.screen_on;
                self.phone_rssi_dbm = p.rssi_dbm;
                // Lens says this each time it has connected, right after the time.
                self.send_mark();
            }
            SystemMessage::SettingsSync(s) => {
                self.sys.wake_mode = s.wake_mode;
                self.sys.distance_preset = s.distance_preset.min(2);
                self.sys.brightness = s.brightness;
                self.sys.brightness_fixed = s.brightness_fixed;
                self.sys.parallax_pct = s.parallax_pct.min(160);
                self.sys.light_home = s.light_home;
                self.sys.tap_sensitivity = s.tap_sensitivity.min(2);
                self.sys.wake_angle_deg = s.wake_angle_deg.clamp(0, 60);
                self.sys.debug_hud = s.debug_hud;
                self.sys.captions_enabled = s.captions_enabled;
                self.sys.translation_enabled = s.translation_enabled;
                self.sys.picture_row = s.picture_row.min(60);
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(HardwareSetting::All(
                    self.settings_sync(),
                )));
                self.push_outbound(ShellOutbound::SyncSettings(self.settings_sync()));
                self.dirty.mark_dirty();
            }
            SystemMessage::AlertRules(message) => self.on_alert_rules(message),
            SystemMessage::SettingsRead => {
                self.push_outbound(ShellOutbound::SyncSettings(self.settings_sync()));
            }
            SystemMessage::OwnSettings(asked) => {
                if asked != OwnSettings::default() {
                    self.sys.look_around = asked.look_around.unwrap_or(self.sys.look_around);
                    self.sys.motion_full = asked.motion_full.unwrap_or(self.sys.motion_full);
                    self.sys.dwell_open = asked.hold_to_open.unwrap_or(self.sys.dwell_open);
                    self.sys.extra_memory = asked.extra_memory.unwrap_or(self.sys.extra_memory);
                    if let Some(eyes) = asked.eyes {
                        self.show_eyes(eyes);
                        self.keep_eyes();
                    }
                    if let Some(level) = asked.crown_level {
                        self.sys.crown_level = level.min(2);
                        self.push_outbound(ShellOutbound::ApplyHardwareSetting(HardwareSetting::CrownLevel(self.sys.crown_level)));
                    }
                    self.dirty.mark_dirty();
                }
                self.push_outbound(ShellOutbound::TellOwnSettings(OwnSettings {
                    look_around: Some(self.sys.look_around),
                    motion_full: Some(self.sys.motion_full),
                    crown_level: Some(self.sys.crown_level),
                    hold_to_open: Some(self.sys.dwell_open),
                    extra_memory: Some(self.sys.extra_memory),
                    extra_memory_note: self.sys.extra_memory_note,
                    eyes: Some(self.eyes_before.unwrap_or(self.sys.eyes)),
                }));
            }
            SystemMessage::HandoffCmd(cmd) => {
                self.handle_handoff_cmd(cmd, registry);
            }
            SystemMessage::GlassesStatus(_) => {
                // Outbound-only telemetry message; ignored if received inbound.
            }
        }
    }

    /// Process an inbound `CHANNEL_NOTIFY` (`0x15`) [`NotifyMessage`].
    pub fn on_notify_message(&mut self, msg: NotifyMessage) {
        match msg {
            NotifyMessage::Toast(toast) => self.push_notification_toast(toast),
            NotifyMessage::Dismiss(d) => {
                if self.toast.dismiss_by_id(d.id) {
                    self.dirty.mark_dirty();
                }
            }
        }
    }

    /// Forward an inbound `CHANNEL_APP` (`0xF1`) [`AppPayload`] to its owning application
    /// (even while that app is running in the background) and apply any resulting [`ShellCmd`]s.
    pub fn on_app_payload(&mut self, payload: &AppPayload, registry: &mut impl AppRegistry) {
        let mut cmds = ShellCmdQueue::new();
        registry.on_protocol(payload, &self.sys, &mut cmds);
        self.process_app_cmds(cmds, registry);
    }

    // ========================================================================
    // Periodic Tick, Power-Saving Render Gate, and Stereoscopic Rendering
    // ========================================================================

    /// Advance shell timers, springs, transitions, overlays, and the active app by `dt_s` seconds.
    pub fn tick(&mut self, dt_s: f32, registry: &mut impl AppRegistry) {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }

        // 1. Advance software wall-clock accumulator (minute changes automatically trigger redraws)
        self.advance_clock(dt_s);

        // Tried in Settings and not kept: as they were.
        if self.eyes_before.is_some()
            && !(self.active_app == AppId::Settings && self.power_state == PowerState::Active)
            && let Some(eyes) = self.eyes_before.take()
        {
            self.show_eyes(eyes);
        }

        // 2. Advance retained animation bank
        self.anim.begin_frame(dt_s);

        // Two taps, and no third after them.
        if let Some(pair) = self.tap_pair.take(self.sys.now_ms) {
            self.mark_moment(pair);
        }

        // 3. Advance Glance split-slide animation & 4.5s auto-sleep timer
        let glance_expired = self
            .glance
            .tick(dt_s, self.power_state == PowerState::Glance);
        if glance_expired {
            self.power_state = PowerState::Off;
            self.charge_ring.cancel_immediate();
            self.dirty.mark_dirty();
            self.emit_status();
        }

        // An open app left alone turns the display off, unless it says it is being followed.
        if self.power_state == PowerState::Active {
            if self.active_idle_s >= ACTIVE_IDLE_SLEEP_S
                && !registry.stays_awake(self.active_app)
                && !registry.capabilities(self.active_app).continuous_render
                // A look lasts a while longer while the head stays up.
                && !self.look_holds()
            {
                self.sleep(false);
            }
        }

        // 4. Advance global page & wake/sleep transitions
        self.transitions.step(dt_s);

        // 5. Advance the pointer, in an app that has one
        if self.pointer.enabled {
            // Keep pointer cursor spring gliding cleanly even between IMU packets.
            let (rx, ry) = self.pointer.raw_position();
            self.pointer
                .update_with_raw_pos(rx, ry, dt_s, &self.app_hits);
            let hovered = self.pointer.hovered();
            if hovered != self.last_app_hovered {
                self.last_app_hovered = hovered;
                self.route_app_input(AppInput::PointerHover(hovered), registry);
            }
        }

        // 6. Advance top-layer Notification Toast spring & TTL auto-dismiss
        self.watch_reading(dt_s);
        self.toast.tick(dt_s);

        // 7. Advance Long-Press Exit Charge Ring (or early-release spring rebound)
        if self.charge_ring.tick(dt_s) {
            self.execute_long_press_action(registry);
        }

        // Under a banner, and while the display comes on or changes apps, apps that move with
        // the head hold still.
        self.sys.hold_still = self.toast.is_visible() || self.transitions.is_active() || self.wake_hold_s > 0.0;
        self.wake_hold_s = (self.wake_hold_s - dt_s).max(0.0);
        // Whether things move: as the wearer set it, and not while walking or on a low battery.
        self.sys.motion = MotionPolicy::resolve(MotionInputs {
            setting_full: self.sys.motion_full,
            walking: self.walk.tick(dt_s),
            battery_pct: self.sys.battery_left_pct.min(self.sys.battery_right_pct),
            display_on: self.should_power_display(),
        });
        if self.sys.motion == MotionPolicy::Reduced {
            // A banner is there, or gone, at once, and so is an app.
            self.toast.settle_now();
            if !self.transitions.is_sleep_collapsing() {
                self.transitions.finish_immediate();
            }
        }

        // 8. Tick foreground app when awake (or finishing a sleep collapse from Active)
        if self.power_state == PowerState::Active {
            if !self.app_entered {
                registry.on_enter(self.active_app, &self.sys);
                self.app_entered = true;
            }
            let mut cmds = ShellCmdQueue::new();
            registry.tick(self.active_app, dt_s, &self.sys, &mut self.anim, &mut cmds);
            self.process_app_cmds(cmds, registry);
        }
        self.look_in_ms = registry.look_in_ms(self.active_app).filter(|_| self.power_state == PowerState::Active);

        self.tell_map(registry.map_page(self.active_app));

        // 9. Emit status update the moment display transitions physically off after exit settles.
        let now_powered = self.should_power_display();
        if self.last_display_powered && !now_powered {
            self.last_display_powered = false;
            self.emit_status();
        } else if now_powered {
            self.last_display_powered = true;
        }
    }

    /// A page with a map is in front, and the phone was told so.
    pub const fn shows_map(&self) -> bool {
        self.map_told.1 != 0
    }

    /// The phone sends where the wearer is, and the streets there, only while the Navigation page
    /// is in front and the display on: it is told when that begins and ends, and meanwhile again
    /// every so often. Without that it stops by itself, should the end not reach it.
    #[inline(never)]
    fn tell_map(&mut self, page: u8) {
        let page = if self.power_state == PowerState::Active && self.sys.ble_connected { page } else { 0 };
        let (at, told) = self.map_told;
        if page == told && (told == 0 || self.sys.now_ms.wrapping_sub(at) < MAP_AGAIN_MS) {
            return;
        }
        // Not for a page that is only passed on the way: not in the first half second.
        if told == 0 && self.active_idle_s < 0.5 {
            self.look_in_ms = Some(self.look_in_ms.unwrap_or(500).min(500));
            return;
        }
        self.map_told = (self.sys.now_ms, page);
        if self.sys.ble_connected {
            self.push_outbound(ShellOutbound::SendDashboardAction(io_local_app_sdk::DashboardAction {
                kind: io_local_app_sdk::DashboardActionKind::Map,
                index: page >> 4,
                rev: 0,
                arg: page & 15,
            }));
        }
    }

    /// Returns `true` if the waveguide micro-LED panels & LCDC must stay powered.
    ///
    /// Returns `false` **only** once in [`PowerState::Off`] AND every sleep exit animation
    /// (Glance split-slide exit, optical sleep collapse, or active Toast)
    /// has completely settled — or immediately when temples are folded.
    #[inline]
    /// With the display on: the hosted app is what the wearer looks at. Only then is it told how the
    /// head moves.
    pub fn hosted_in_front(&self) -> bool {
        self.active_app == AppId::Hosted && self.power_state == PowerState::Active && self.sys.ble_connected
    }

    pub fn should_power_display(&self) -> bool {
        if !self.sys.temple_open {
            return false;
        }
        if self.alarm.is_up() {
            return true;
        }
        match self.power_state {
            PowerState::Active | PowerState::Glance => true,
            PowerState::Off => {
                self.glance.is_visible()
                    || self.transitions.is_active()
                    || self.toast.is_visible()
            }
        }
    }

    /// Returns `true` if any shell or app spring, tween, transition, or pointer is still moving.
    pub fn has_active_animations(&self) -> bool {
        !self.alarm.is_up() && (self.anim.has_active()
            || self.transitions.is_active()
            || self.glance.is_animating()
            || self.toast.is_animating()
            || self.charge_ring.is_animating()
            || self.pointer.is_active())
    }

    /// Power-saving render gate: returns `false` when the display is off OR when the UI
    /// state hash is unchanged, all animations have settled, and the active app does not
    /// request continuous rendering — allowing GPU & LCDC clocks to draw zero power.
    pub fn needs_render(&mut self, registry: &impl AppRegistry) -> bool {
        if !self.should_power_display() {
            self.dirty.force_redraw = false;
            self.dirty.anim_active = false;
            self.dirty.continuous_render = false;
            return false;
        }

        let hash = self.compute_state_hash(registry);
        let anim_active = self.has_active_animations();
        let continuous = !self.alarm.is_up()
            && self.power_state == PowerState::Active
            && registry.capabilities(self.active_app).continuous_render;

        self.dirty.update(hash, anim_active, continuous);
        self.dirty.needs_render()
    }

    /// Recommended scheduler sleep interval (milliseconds) before polling the next frame.
    ///
    /// - `0 ms`: immediate redraw needed due to state change.
    /// - `16 ms` (~60 Hz): smooth animations, transitions, and continuous app motion
    ///   (3D nav, QQ Music lyric sweep).
    /// - Smart idle up to `5000 ms` ([`DirtyTracker::MAX_IDLE_SLEEP_MS`]): wakes promptly for
    ///   minute rollovers, Glance idle timeout, and active Toast TTL updates without polling
    ///   4×/sec while completely static.
    pub fn recommended_sleep_ms(&self) -> u32 {
        if !self.should_power_display() {
            return DirtyTracker::MAX_IDLE_SLEEP_MS;
        }
        let base = self
            .dirty
            .recommended_sleep_ms_with_next_minute(self.sys.second);
        if base == 0 {
            return 0;
        }
        let mut sleep_ms = base;
        if self.toast.is_animating() && DirtyTracker::DEFAULT_ACTIVE_FRAME_MS < sleep_ms {
            sleep_ms = DirtyTracker::DEFAULT_ACTIVE_FRAME_MS;
        }
        // A banner held past its time does not move: it is only looked at whether it is still read.
        if self.toast.is_held() {
            sleep_ms = sleep_ms.min(100);
        }
        if self.power_state == PowerState::Glance && sleep_ms > 100 {
            let rem_ms = libm::ceilf(self.glance.remaining_idle_s() * 1000.0) as u32;
            sleep_ms = rem_ms.clamp(DirtyTracker::DEFAULT_ACTIVE_FRAME_MS, sleep_ms);
        }
        // Wake in time to turn the display off when an open app has been left alone.
        if self.power_state == PowerState::Active && sleep_ms > 100 {
            let rem_s = (ACTIVE_IDLE_SLEEP_S - self.active_idle_s).max(0.25);
            let rem_ms = libm::ceilf(rem_s * 1000.0) as u32;
            sleep_ms = rem_ms.clamp(DirtyTracker::DEFAULT_ACTIVE_FRAME_MS, sleep_ms);
        }
        // Over a home app the menu goes back by itself when left alone: look in on it twice a
        // second. (With no home app it is the bottom of everything and stays.)
        if self.power_state == PowerState::Active
            && self.home.is_some()
            && self.active_app == AppId::Hub
            && sleep_ms > 500
        {
            sleep_ms = 500;
        }
        // The open app keeps time of its own.
        sleep_ms = sleep_ms.min(self.look_in_ms.unwrap_or(sleep_ms));
        if let Some(due) = self.tap_pair.due_in(self.sys.now_ms) {
            sleep_ms = sleep_ms.min(due.max(DirtyTracker::DEFAULT_ACTIVE_FRAME_MS));
        }
        if sleep_ms > 100 && self.sys.second == 59 {
            let rem_s = (1.0 - self.clock_frac_s).max(0.05);
            let rem_ms = libm::ceilf(rem_s * 1000.0) as u32;
            if rem_ms < sleep_ms {
                sleep_ms = rem_ms;
            }
        }
        sleep_ms
    }

    /// Render a complete single-eye (or mono) frame and commit [`DirtyTracker`] + [`DefaultAnimBank`].
    ///
    /// For dual-eye hardware rendering (`+1.0` Left, `-1.0` Right), call [`Self::render_eye`]
    /// for each eye and then call [`Self::finish_frame`] once per frame.
    pub fn render<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        registry: &mut impl AppRegistry,
    ) {
        self.render_scene(painter, registry);
        self.finish_frame(registry);
    }

    /// Render one stereoscopic eye (`eye_sign`: `+1.0` Left, `-1.0` Right, `0.0` Mono)
    /// without yet committing frame completion. Pair with [`Self::finish_frame`].
    pub fn render_eye<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        eye_sign: f32,
        registry: &mut impl AppRegistry,
    ) {
        painter.set_eye(eye_sign, self.sys.parallax_scale());
        self.render_scene(painter, registry);
    }

    /// Commit frame completion after rendering one or both stereoscopic eyes:
    /// garbage-collects unused settled slots in `AnimBank` and marks `DirtyTracker` clean.
    pub fn finish_frame(&mut self, registry: &impl AppRegistry) {
        self.anim.end_frame();
        if self.should_power_display() {
            let hash = self.compute_state_hash(registry);
            let anim_active = self.has_active_animations();
            let continuous = !self.alarm.is_up()
                && self.power_state == PowerState::Active
                && registry.capabilities(self.active_app).continuous_render;
            self.dirty.update(hash, anim_active, continuous);
        }
        self.dirty.mark_rendered();
    }

    /// Compute the deterministic 64-bit UI state digest used by [`DirtyTracker`].
    pub fn compute_state_hash(&self, registry: &impl AppRegistry) -> u64 {
        let mut h = StateHasher::new();
        if self.alarm.is_up() {
            // Nothing else is on the display.
            self.alarm.state_hash(&mut h);
            h.write_u8(self.sys.hour);
            h.write_u8(self.sys.minute);
            h.write_bool(self.sys.mirroring);
            return h.finish();
        }
        h.write_u8(self.power_state as u8);
        h.write_u8(self.active_app.as_u8());
        self.sys.hash_clock_and_power(&mut h);
        h.write_u8(self.sys.distance_preset);
        h.write_u8(self.sys.brightness);
        h.write_u8(self.sys.parallax_pct);
        h.write_bool(self.sys.light_home);
        h.write_u8(self.sys.wake_mode.to_u8());
        h.write_u8(self.sys.tap_sensitivity);
        h.write_u8(self.sys.wake_angle_deg);
        h.write_bool(self.sys.handoff_active);
        h.write_bool(self.sys.phone_charging);
        h.write_bool(self.sys.font_ready);
        h.write_bool(self.sys.debug_hud);
        h.write_bool(self.sys.mirroring);
        if self.sys.debug_hud {
            h.write_u16(self.sys.fps_x10);
            h.write_u32(self.sys.perf_build_us / 500);
            h.write_u32(self.sys.perf_atlas_misses);
            h.write_i32((self.sys.imu_yaw_x10 / 5) as i32);
            h.write_i32((self.sys.imu_pitch_x10 / 5) as i32);
        }

        let unread_slots = (self.sys.unread_count as usize).min(self.sys.unread_apps.len());
        for i in 0..unread_slots {
            h.write_u8(self.sys.unread_apps[i].to_u8());
        }
        h.write_str(self.sys.live_music_hint.as_str());

        self.glance.state_hash(&mut h);
        self.toast.state_hash(&mut h);
        self.charge_ring.state_hash(&mut h);

        h.write_bool(self.transitions.is_active());
        if self.transitions.is_active() {
            h.write_f32_quantized(self.transitions.state().raw_progress(), 0.004);
        }

        h.write_bool(self.pointer.enabled);
        if self.pointer.enabled {
            let (px, py) = self.pointer.position();
            h.write_f32_quantized(px, 0.25);
            h.write_f32_quantized(py, 0.25);
            h.write_u64(self.pointer.hovered().map_or(0, |w| w.raw()));
        }

        if self.power_state == PowerState::Active || self.transitions.is_sleep_collapsing() {
            registry.state_hash(self.active_app, &mut h);
            if let Some(out_app) = self.transitions.outgoing_app()
                && out_app != self.active_app
            {
                registry.state_hash(out_app, &mut h);
            }
        }

        h.finish()
    }

    // ========================================================================
    // Internal Scene Composition & Helpers
    // ========================================================================

    fn render_scene<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        registry: &mut impl AppRegistry,
    ) {
        painter.clear(luma::BG);
        if !self.should_power_display() {
            return;
        }
        if self.alarm.is_up() {
            self.sys.covered_px = 0;
            self.alarm.render(painter, &self.sys);
            self.render_mirror_mark(painter);
            return;
        }
        self.sys.words_above = self.words_above();
        // What a banner covers it covers whole: the page is drawn only below it.
        let covered = libm::floorf(self.toast.covers(painter)) - 1.0;
        self.sys.covered_px = covered.clamp(0.0, VIEWPORT_H) as u8;

        // Global long-press gentle screen scale-down (`1.0 -> 0.92`, rebounding on early release)
        let charge_progress = self.charge_ring.display_progress();
        let charge_active = self.charge_ring.is_visible() && charge_progress > 0.008;
        let active_hold_dim = if charge_active {
            io_local_anim::clamp01(1.0 - 0.55 * charge_progress)
        } else {
            1.0
        };
        let charge_scale = self.charge_ring.screen_scale();
        let root_props = if libm::fabsf(charge_scale - 1.0) > 1e-4 {
            VisualProps::scaled_around(VIEWPORT_CX, VIEWPORT_CY, charge_scale)
        } else {
            VisualProps::IDENTITY
        };

        if self.sys.covered_px > 0 {
            painter.push_clip(RectF::from_min_max(-40.0, covered, VIEWPORT_W + 40.0, VIEWPORT_H + 40.0));
        }
        painter.with_layer(root_props, |p| {
            // 1. Active App / Cross-Page Transition / Optical Wake & Sleep Collapse
            let show_active_content =
                self.power_state == PowerState::Active || self.transitions.is_sleep_collapsing();

            if show_active_content {
                // The fullest page there can be leaves no room for the ring of a long press: it
                // goes without its last row meanwhile, not the ring without a part of itself.
                let words = self.app_words[self.active_app.as_u8() as usize] as usize + CHARGE_WORDS as usize;
                let cut = self.charge_ring.is_visible() && p.backend().room_words().is_some_and(|room| words > room);
                if cut {
                    p.push_clip(RectF::from_min_max(-40.0, -40.0, VIEWPORT_W + 40.0, LAST_ROW_Y));
                }
                p.with_opacity(active_hold_dim, |pa| {
                    self.render_active_layer(pa, registry);
                });
                if cut {
                    p.pop_clip();
                }
            }

            // 2. Restrained Split-Slide Glance Bar (active or fading out to Sleep / Active)
            if self.glance.is_visible() {
                let toast_dim = 1.0 - 0.65 * self.toast.visibility_01();
                self.glance
                    .render(p, &self.sys, toast_dim * active_hold_dim);
            }
        });
        if self.sys.covered_px > 0 {
            painter.pop_clip();
        }

        // 4. Top-Layer Notification Toast Overlay (`y: -58 -> 8`, `depth::ELEVATED`)
        if self.toast.is_visible() {
            self.toast.render(painter, self.active_app == AppId::Prompter && self.power_state == PowerState::Active);
        }

        // 5. Long-Press Exit Charge Ring (`EaseOutCubic` radial gauge on `depth::HOVER`)
        if self.charge_ring.is_visible() {
            let target = self.charge_ring.fired().unwrap_or_else(|| self.current_long_press_target(registry));
            self.charge_ring.render(painter, target);
        }

        // 6. Topmost Subpixel Radial IMU Pointer (`depth::CURSOR`, no-op when disabled)
        self.pointer.draw(painter);

        self.render_mirror_mark(painter);

        // 7. Optional Top-Left Real-Time Performance Debug HUD (ASCII-only, <0.2 ms, zero CJK reads)
        if self.sys.debug_hud && matches!(self.power_state, PowerState::Active | PowerState::Glance)
        {
            self.render_debug_hud(painter);
        }
    }

    /// The picture is being copied to the phone: said on every screen, over everything.
    fn render_mirror_mark<B: RenderBackend>(&self, painter: &mut StereoPainter<'_, B>) {
        if self.sys.mirroring {
            let (x, y) = MIRROR_MARK;
            painter.fill_circle(x, y, 8.5, luma::BG, 255);
            painter.stroke_circle(x, y, 6.0, 1.5, luma::BRIGHT, 255);
            painter.fill_circle(x, y, 2.5, luma::BRIGHT, 255);
        }
    }

    fn render_debug_hud<B: RenderBackend>(&self, painter: &mut StereoPainter<'_, B>) {
        const PILL_RECT: RectF = RectF::new(6.0, 4.0, 248.0, 26.0);

        let b_d10 = (self.sys.perf_build_us / 100).min(999);
        let g_d10 = (self.sys.perf_gpu_us / 100).min(999);
        let p_d10 = (self.sys.perf_pack_us / 100).min(999);
        let s_d10 = (self.sys.perf_scan_us / 100).min(999);

        let mut line1: String<64> = String::new();
        let _ = write!(
            &mut line1,
            "{}.{}FPS B{}.{} G{}.{} P{}.{} S{}.{} R{}",
            self.sys.fps_x10 / 10,
            self.sys.fps_x10 % 10,
            b_d10 / 10,
            b_d10 % 10,
            g_d10 / 10,
            g_d10 % 10,
            p_d10 / 10,
            p_d10 % 10,
            s_d10 / 10,
            s_d10 % 10,
            u8::from(self.sys.perf_replayed),
        );

        let app_code = match self.active_app {
            AppId::Hub => "Hub",
            AppId::Nav => "Nav",
            AppId::Music => "Mus",
            AppId::Settings => "Set",
            AppId::Dashboard => "Dash",
            AppId::Hosted => "Host",
            AppId::Prompter => "Pro",
        };
        let yaw_deg = self.sys.imu_yaw_x10 / 10;
        let pitch_deg = self.sys.imu_pitch_x10 / 10;

        let mut line2: String<64> = String::new();
        let _ = write!(
            &mut line2,
            "{} ATL {}/{}/{} IMU {:+},{:+} {}%",
            app_code,
            self.sys.perf_atlas_hits,
            self.sys.perf_atlas_misses,
            self.sys.perf_atlas_evicts,
            yaw_deg,
            pitch_deg,
            self.sys.battery_left_pct,
        );

        let layer = VisualProps::IDENTITY.with_depth(depth::ELEVATED);
        painter.with_layer(layer, |p| {
            p.fill_rect(PILL_RECT, 4.0, luma::BG, 180);
            p.stroke_rect(PILL_RECT, 4.0, 1.0, luma::SUBTLE, 140);
            p.draw_text(
                line1.as_str(),
                11.0,
                11.5,
                10,
                luma::BRIGHT,
                235,
                TextAlign::Left,
            );
            p.draw_text(
                line2.as_str(),
                11.0,
                23.0,
                10,
                luma::TEXT,
                210,
                TextAlign::Left,
            );
        });
    }

    /// About how many words what is drawn over the open app takes now: see `Self::app_words`.
    fn words_above(&self) -> u16 {
        let mut words = 0;
        if self.toast.is_visible() {
            words += TOAST_WORDS;
        }
        if self.charge_ring.is_visible() {
            words += CHARGE_WORDS;
        }
        if self.sys.mirroring {
            words += MIRROR_WORDS;
        }
        words
    }

    /// Whether the page being left can be drawn with the one opened: both, and what is over
    /// them, have room in the command list. If not only the one opened is drawn. Both at once
    /// would lose the last parts of the page opened, and those are what is being waited for.
    fn both_fit<B: RenderBackend>(&mut self, painter: &StereoPainter<'_, B>, left: AppId) -> bool {
        if self.draw_left.is_none() {
            let words = |app: AppId| self.app_words[app.as_u8() as usize] as usize;
            let need = words(left) + words(self.active_app) + self.words_above() as usize;
            // Counted at rest. While they grow and shrink they take a little more.
            self.draw_left = Some(painter.backend().room_words().is_none_or(|room| need + need / 16 <= room));
        }
        self.draw_left == Some(true)
    }

    fn render_active_layer<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        registry: &mut impl AppRegistry,
    ) {
        self.app_hits.clear();

        if self.transitions.is_page_transition()
            && let Some(out_app) = self.transitions.outgoing_app()
            && out_app != self.active_app
        {
            let out_props = self.transitions.outgoing_visual_props();
            let in_props = self.transitions.incoming_visual_props();
            let mut dummy_hits = HitTable::<32>::new();
            let both = self.both_fit(painter, out_app);

            if self.transitions.mode() == ShellTransitionMode::CloseToHub {
                // Incoming Hub expands softly behind, outgoing App shrinks back toward anchor on top.
                painter.with_layer(in_props, |pi| {
                    registry.render(
                        self.active_app,
                        pi,
                        &self.sys,
                        &mut self.anim,
                        &mut self.app_hits,
                    );
                });
                if both {
                    painter.with_layer(out_props, |po| {
                        registry.render(out_app, po, &self.sys, &mut self.anim, &mut dummy_hits);
                    });
                }
            } else {
                // Outgoing Hub scales & fades gently behind, incoming App expands from anchor in front.
                if both {
                    painter.with_layer(out_props, |po| {
                        registry.render(out_app, po, &self.sys, &mut self.anim, &mut dummy_hits);
                    });
                }
                painter.with_layer(in_props, |pi| {
                    registry.render(
                        self.active_app,
                        pi,
                        &self.sys,
                        &mut self.anim,
                        &mut self.app_hits,
                    );
                });
            }
            return;
        }
        self.draw_left = None;

        // Wake optical expand or Sleep optical collapse wrapper
        if self.transitions.is_active() {
            let props = self.transitions.incoming_visual_props();
            painter.with_layer(props, |pt| {
                registry.render(
                    self.active_app,
                    pt,
                    &self.sys,
                    &mut self.anim,
                    &mut self.app_hits,
                );
            });
        } else {
            let before = painter.backend().room_words();
            registry.render(
                self.active_app,
                painter,
                &self.sys,
                &mut self.anim,
                &mut self.app_hits,
            );
            let whole = !self.toast.is_visible() && !self.charge_ring.is_visible();
            if let (Some(before), Some(after), true) = (before, painter.backend().room_words(), whole) {
                self.app_words[self.active_app.as_u8() as usize] = before.saturating_sub(after).min(u16::MAX as usize) as u16;
            }
        }
    }

    /// What [`Self::execute_long_press_action`] would do now.
    pub fn current_long_press_target(&self, registry: &impl AppRegistry) -> LongPressTarget {
        if self.sys.handoff_active {
            LongPressTarget::EndHandoff
        } else if self.power_state != PowerState::Active {
            LongPressTarget::Sleep
        } else if self.active_app != self.base() {
            LongPressTarget::ExitToHub
        } else {
            match registry.hold_use(self.active_app) {
                HoldUse::Sleep => LongPressTarget::Sleep,
                HoldUse::FirstScreen => LongPressTarget::FirstScreen,
                HoldUse::NewTopic => LongPressTarget::NewTopic,
                HoldUse::ClearAll => LongPressTarget::ClearAll,
            }
        }
    }

    fn execute_long_press_action(&mut self, registry: &mut impl AppRegistry) {
        self.charge_ring.set_fired(self.current_long_press_target(registry));
        if self.sys.handoff_active {
            self.end_handoff_if_active();
            if self.active_app != AppId::Hub {
                self.close_to_hub_internal(registry);
            } else {
                self.sync_pointer_for_current_state(registry);
                self.emit_status();
            }
        } else if self.power_state == PowerState::Active && self.active_app != self.base() {
            registry.held(self.active_app);
            self.close_to_hub_internal(registry);
        } else {
            // On the home app a long press first goes back to its first screen, and only from
            // there puts the display to sleep.
            let mut cmds = ShellCmdQueue::new();
            if self.power_state == PowerState::Active && registry.held(self.active_app) {
                self.active_idle_s = 0.0;
                self.dirty.mark_dirty();
            } else if self.power_state == PowerState::Active && registry.go_home(self.active_app, &self.sys, &mut cmds) {
                self.process_app_cmds(cmds, registry);
                self.emit_status();
            } else {
                self.sleep(false);
            }
        }
    }

    /// Where closing an app leads, and where a long press puts the display to sleep: the home
    /// app if one is set (see [`Self::set_home`]), the hub of tiles if not.
    fn base(&self) -> AppId {
        self.home.unwrap_or(AppId::Hub)
    }

    /// Have the wake gesture open `app` directly, for [`LOOK_SLEEP_S`], in place of the clock
    /// glance that needs a press to get any further. `None` is the glance.
    pub fn set_look_opens(&mut self, app: Option<AppId>) {
        self.look_opens = app;
    }

    /// Make `app` the screen the glasses start on, wake to and come back to when anything else
    /// is closed, in place of the hub of tiles, which is then never shown. Shows it now.
    pub fn set_home(&mut self, app: AppId, registry: &mut impl AppRegistry) {
        self.home = Some(app);
        self.look_opens = Some(app);
        if self.power_state == PowerState::Active {
            self.open_app_internal(app, (VIEWPORT_CX, VIEWPORT_CY), registry);
        }
    }

    /// Open the app menu over whatever is showing.
    pub fn open_menu(&mut self, registry: &mut impl AppRegistry) {
        self.open_app_internal(AppId::Hub, (VIEWPORT_CX, VIEWPORT_CY), registry);
    }

    /// Open the Settings app directly.
    pub fn open_settings(&mut self, registry: &mut impl AppRegistry) {
        self.open_app_internal(AppId::Settings, (VIEWPORT_CX, VIEWPORT_CY), registry);
    }

    /// What is being made on the phone is to be seen on the home app's first screen. When that
    /// `begins` it comes to the front, with the display on; a change after that only keeps the
    /// display on, or brings it back, and leaves the wearer wherever they have gone since.
    pub fn show_home(&mut self, begins: bool, registry: &mut impl AppRegistry) {
        if !begins && self.power_state == PowerState::Active {
            self.active_idle_s = 0.0;
            return;
        }
        if self.power_state != PowerState::Active {
            self.wake_to_active(registry);
        }
        if self.active_app != self.base() {
            self.close_to_hub_internal(registry);
        } else {
            for _ in 0..4 {
                let mut cmds = ShellCmdQueue::new();
                if !registry.go_home(self.active_app, &self.sys, &mut cmds) {
                    break;
                }
                self.process_app_cmds(cmds, registry);
            }
        }
        self.dirty.mark_dirty();
    }

    fn open_app_internal(
        &mut self,
        target: AppId,
        anchor: (f32, f32),
        registry: &mut impl AppRegistry,
    ) {
        let was_off = self.power_state == PowerState::Off;
        if self.power_state != PowerState::Active {
            let was_glance = self.power_state == PowerState::Glance;
            self.power_state = PowerState::Active;
            if was_glance || self.glance.is_visible() {
                self.glance.start_exit_to_active();
            } else {
                self.glance.hide_immediate();
            }
        }
        // Opened from the phone after a long rest, it would else go dark again at the next tick.
        self.active_idle_s = 0.0;
        let prev = self.active_app;
        if prev != target {
            if self.app_entered {
                registry.on_exit(prev);
            }
            self.active_app = target;
            registry.on_enter(target, &self.sys);
            self.app_entered = true;
            if target == AppId::Hub {
                self.transitions.start_close_to_hub(prev);
            } else {
                self.transitions.start_open_app(prev, target, anchor);
            }
        } else if !self.app_entered {
            registry.on_enter(target, &self.sys);
            self.app_entered = true;
            self.wake_transition(target, was_off);
        } else {
            self.wake_transition(target, was_off);
        }
        if was_off {
            // What was in front when the display went off is not shown again on the way.
            self.wake_transition(target, true);
        }
        self.sync_pointer_for_current_state(registry);
        self.dirty.reset();
        self.emit_status();
    }

    /// The display comes on with `app` in front. On one that was off nothing grows or fades in:
    /// the first picture is the whole one.
    fn wake_transition(&mut self, app: AppId, was_off: bool) {
        if was_off {
            self.transitions.finish_immediate();
            self.wake_hold_s = WAKE_HOLD_S;
        } else {
            self.transitions.start_wake_active(app);
        }
    }

    fn close_to_hub_internal(&mut self, registry: &mut impl AppRegistry) {
        if let Some(home) = self.home {
            // With a home app there is no going back to the tiles: closing leads home, and
            // closing home leaves things as they are.
            if self.active_app == home {
                self.sync_pointer_for_current_state(registry);
            } else {
                self.open_app_internal(home, (VIEWPORT_CX, VIEWPORT_CY), registry);
            }
            return;
        }
        if self.active_app == AppId::Hub {
            self.sync_pointer_for_current_state(registry);
            return;
        }
        let prev = self.active_app;
        if self.app_entered {
            registry.on_exit(prev);
        }
        self.active_app = AppId::Hub;
        registry.on_enter(AppId::Hub, &self.sys);
        self.app_entered = true;
        self.transitions.start_close_to_hub(prev);
        self.sync_pointer_for_current_state(registry);
        self.dirty.mark_dirty();
        self.emit_status();
    }

    fn handle_handoff_cmd(&mut self, cmd: HandoffCmd, registry: &mut impl AppRegistry) {
        match cmd {
            HandoffCmd::StartNav | HandoffCmd::StartMusic => {
                let target = match cmd {
                    HandoffCmd::StartNav => AppId::Nav,
                    HandoffCmd::StartMusic => AppId::Music,
                    _ => unreachable!(),
                };
                self.sys.handoff_active = true;
                self.handoff_paused_by_phone = false;
                self.handoff_app = Some(target);
                if !self.sys.temple_open {
                    return;
                }
                self.open_app_internal(target, (VIEWPORT_CX, VIEWPORT_CY), registry);
            }

            HandoffCmd::WakeHome => {
                self.handoff_paused_by_phone = false;
                if !self.sys.temple_open {
                    return;
                }
                if self.active_app != AppId::Hub {
                    let was_glance = self.power_state == PowerState::Glance;
                    self.power_state = PowerState::Active;
                    if was_glance || self.glance.is_visible() {
                        self.glance.start_exit_to_active();
                    } else {
                        self.glance.hide_immediate();
                    }
                    self.close_to_hub_internal(registry);
                } else {
                    self.wake_to_active(registry);
                }
            }

            HandoffCmd::PauseByPhoneWake => {
                // Phone screen turned ON: immediately sleep glasses display (`Off`) while
                // keeping projection marked paused so it can seamlessly resume later.
                self.handoff_paused_by_phone = true;
                self.phone_screen_on = true;
                self.sleep(false);
            }

            HandoffCmd::StopProjection => {
                // Phone notification closed or target activity exited: clear handoff and
                // return to Hub (staying asleep if already sleeping/paused).
                self.sys.handoff_active = false;
                self.handoff_paused_by_phone = false;
                self.handoff_app = None;
                if self.power_state == PowerState::Off {
                    if self.active_app != AppId::Hub {
                        if self.app_entered {
                            registry.on_exit(self.active_app);
                            self.app_entered = false;
                        }
                        self.active_app = AppId::Hub;
                    }
                    self.emit_status();
                } else {
                    self.close_to_hub_internal(registry);
                    self.emit_status();
                }
            }
        }
    }

    /// Whether the banner showing is one the glasses put up themselves.
    fn own_toast_presenting(&self) -> bool {
        self.toast.is_presenting() && self.toast.active_toast().is_some_and(|toast| toast.id == io_local_app_sdk::OWN_TOAST_ID)
    }

    fn push_notification_toast(&mut self, toast: NotificationToast) {
        // Record unread badge & push most recent app kind into `sys.unread_apps[0]`.
        // A banner of the glasses' own is nothing to read later, so it is not counted.
        if toast.id != io_local_app_sdk::OWN_TOAST_ID {
            self.sys.unread_count = self.sys.unread_count.saturating_add(1).min(99);
            for i in (1..self.sys.unread_apps.len()).rev() {
                self.sys.unread_apps[i] = self.sys.unread_apps[i - 1];
            }
            self.sys.unread_apps[0] = toast.app;
        }

        if !self.sys.temple_open {
            return;
        }

        let Some(toast) = self.by_the_rules(toast) else { return };
        self.banner_came();
        self.toast.show(toast);
        if self.power_state == PowerState::Glance {
            self.glance.reset_idle_timer();
        }
        self.dirty.mark_dirty();
    }

    fn route_app_input(&mut self, input: AppInput, registry: &mut impl AppRegistry) {
        if !self.app_entered {
            registry.on_enter(self.active_app, &self.sys);
            self.app_entered = true;
        }
        let mut cmds = ShellCmdQueue::new();
        registry.on_input(self.active_app, input, &self.sys, &mut self.anim, &mut cmds);
        self.process_app_cmds(cmds, registry);
    }

    fn process_app_cmds(&mut self, cmds: ShellCmdQueue, registry: &mut impl AppRegistry) {
        for cmd in cmds {
            match cmd {
                ShellCmd::OpenApp { app, anchor } => {
                    self.open_app_internal(app, anchor, registry);
                }
                ShellCmd::OpenMenu => {
                    self.open_app_internal(AppId::Hub, (VIEWPORT_CX, VIEWPORT_CY), registry);
                }
                ShellCmd::OpenDashboard(view) => self.open_dashboard(view, registry),
                ShellCmd::CloseApp => {
                    let was_handoff = self.sys.handoff_active;
                    if was_handoff {
                        self.sys.handoff_active = false;
                        self.handoff_paused_by_phone = false;
                        self.handoff_app = None;
                        self.push_outbound(ShellOutbound::HandoffEndedByGlasses);
                    }
                    self.close_to_hub_internal(registry);
                    if was_handoff {
                        self.emit_status();
                    }
                }
                ShellCmd::SleepNow => {
                    self.sleep(false);
                }
                ShellCmd::UpdateSetting(delta) => {
                    self.apply_setting_delta(delta);
                }
                ShellCmd::SendMusicControl(ctrl) => {
                    self.push_outbound(ShellOutbound::SendMusicControl(ctrl));
                }
                ShellCmd::SendDashboardAction(action) => {
                    self.push_outbound(ShellOutbound::SendDashboardAction(action));
                }
                ShellCmd::SendHosted(reply) => {
                    self.push_outbound(ShellOutbound::SendHosted(reply));
                }
                ShellCmd::SendPrompter(place) => {
                    self.push_outbound(ShellOutbound::SendPrompter(place));
                }
                ShellCmd::PressNotification { uid, positive } => {
                    self.push_outbound(ShellOutbound::PressNotification { uid, positive });
                }
                ShellCmd::Reply { uid, index, tag } => {
                    self.push_outbound(ShellOutbound::Reply { uid, index, tag });
                }
                ShellCmd::ShowToast(toast) => {
                    self.push_notification_toast(toast);
                }
                ShellCmd::SetLiveMusicHint(hint) => {
                    self.sys.live_music_hint = hint;
                }
            }
        }
    }

    fn open_dashboard(&mut self, view: io_local_app_sdk::DashboardView, registry: &mut impl AppRegistry) {
        // The view is in the snapshot for this one `on_enter` and no longer.
        self.sys.launch_view = Some(view);
        if self.active_app == AppId::Dashboard && self.app_entered {
            registry.on_enter(AppId::Dashboard, &self.sys);
            self.dirty.mark_dirty();
        }
        // On a dark display it is lit, too.
        if self.active_app != AppId::Dashboard || !self.app_entered || self.power_state != PowerState::Active {
            self.open_app_internal(AppId::Dashboard, (VIEWPORT_CX, VIEWPORT_CY), registry);
        }
        self.sys.launch_view = None;
    }

    /// The number of the phone's banner that shows, if a turn of the crown now is to open it: one
    /// begun since the crown last stopped, and down, with the last line of the message in sight. Any
    /// other turn holds the banner or moves through it.
    fn banner_turned(&self, delta: i16) -> Option<u32> {
        let free = delta > 0 && self.sys.crown_new_turn && self.toast.is_at_end();
        let banner = self.toast.active_toast().filter(|_| free)?.id;
        io_local_protocol::alerts::banner_kind(banner).map(|_| banner)
    }

    fn show_eyes(&mut self, eyes: EyeFit) {
        self.sys.eyes = eyes;
        self.push_outbound(ShellOutbound::ApplyHardwareSetting(HardwareSetting::Eyes(self.sys.eyes)));
        self.dirty.mark_dirty();
    }

    fn keep_eyes(&mut self) {
        self.eyes_before = None;
        self.push_outbound(ShellOutbound::KeepEyes(self.sys.eyes));
    }

    fn apply_setting_delta(&mut self, delta: SettingDelta) {
        let mut sync_to_phone = true;
        match delta {
            SettingDelta::CycleWakeMode => {
                self.sys.wake_mode = match self.sys.wake_mode {
                    WakeMode::HeadUp => WakeMode::HeadDown,
                    WakeMode::HeadDown => WakeMode::Off,
                    WakeMode::Off => WakeMode::HeadUp,
                };
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::WakeMode(self.sys.wake_mode),
                ));
            }
            SettingDelta::SetWakeMode(mode) => {
                self.sys.wake_mode = mode;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::WakeMode(mode),
                ));
            }
            SettingDelta::CycleDistancePreset => {
                self.sys.distance_preset = (self.sys.distance_preset + 1) % 3;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::DistancePreset(self.sys.distance_preset),
                ));
            }
            SettingDelta::SetDistancePreset(preset) => {
                self.sys.distance_preset = preset.min(2);
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::DistancePreset(self.sys.distance_preset),
                ));
            }
            SettingDelta::SetBrightness(val) => {
                self.sys.brightness = val;
                self.sys.brightness_fixed &= val != io_local_app_sdk::BRIGHTNESS_AUTO;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::Brightness(val),
                ));
            }
            SettingDelta::CycleParallax => {
                self.sys.parallax_pct = match self.sys.parallax_pct {
                    0..=30 => 60,
                    31..=80 => 100,
                    81..=120 => 140,
                    _ => 0,
                };
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::ParallaxPct(self.sys.parallax_pct),
                ));
            }
            SettingDelta::SetParallaxPct(pct) => {
                self.sys.parallax_pct = pct.min(160);
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::ParallaxPct(self.sys.parallax_pct),
                ));
            }
            SettingDelta::ToggleLightHome => {
                self.sys.light_home = !self.sys.light_home;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::LightHome(self.sys.light_home),
                ));
            }
            SettingDelta::ToggleLookAround => {
                self.sys.look_around = !self.sys.look_around;
            }
            SettingDelta::ToggleDwellOpen => {
                self.sys.dwell_open = !self.sys.dwell_open;
            }
            SettingDelta::ToggleMotion => {
                self.sys.motion_full = !self.sys.motion_full;
            }
            SettingDelta::ToggleFactoryDepth => {
                self.sys.factory_depth = !self.sys.factory_depth;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::FactoryDepth(self.sys.factory_depth),
                ));
            }
            SettingDelta::ToggleExtraMemory => {
                self.sys.extra_memory = !self.sys.extra_memory;
            }
            SettingDelta::SetCrownLevel(level) => {
                self.sys.crown_level = level.min(2);
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::CrownLevel(self.sys.crown_level),
                ));
            }
            SettingDelta::SetEyes(eyes) => {
                sync_to_phone = false;
                self.eyes_before.get_or_insert(self.sys.eyes);
                self.show_eyes(eyes);
            }
            SettingDelta::KeepEyes => {
                sync_to_phone = false;
                self.keep_eyes();
            }
            // The firmware sees it change, fetches that one and puts it in its place.
            SettingDelta::SetDashboard(slot) => {
                sync_to_phone = false;
                self.sys.dashboard = slot;
            }
            SettingDelta::ToggleDebugHud => {
                self.sys.debug_hud = !self.sys.debug_hud;
            }
            SettingDelta::SetDebugHud(enabled) => {
                self.sys.debug_hud = enabled;
            }
            SettingDelta::CycleTapSensitivity => {
                self.sys.tap_sensitivity = (self.sys.tap_sensitivity + 1) % 3;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::TapSensitivity(self.sys.tap_sensitivity),
                ));
            }
            SettingDelta::SetTapSensitivity(sens) => {
                self.sys.tap_sensitivity = sens.min(2);
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::TapSensitivity(self.sys.tap_sensitivity),
                ));
            }
            SettingDelta::StepWakeAngle(delta_deg) => {
                let next = (self.sys.wake_angle_deg as i16 + delta_deg as i16).clamp(0, 60) as u8;
                self.sys.wake_angle_deg = next;
                self.push_outbound(ShellOutbound::ApplyHardwareSetting(
                    HardwareSetting::WakeAngleDeg(next),
                ));
            }
            SettingDelta::RequestStockRollback => {
                sync_to_phone = false;
                self.push_outbound(ShellOutbound::RequestStockRollback);
            }
        }
        if sync_to_phone {
            self.push_outbound(ShellOutbound::SyncSettings(self.settings_sync()));
        }
        self.dirty.mark_dirty();
    }

    fn sync_pointer_for_current_state(&mut self, registry: &impl AppRegistry) {
        let should_enable = self.power_state == PowerState::Active
            && registry.capabilities(self.active_app).imu_pointer;
        if should_enable {
            if !self.pointer.enabled {
                self.pointer.set_enabled(true);
                self.pointer
                    .recenter(self.last_imu_yaw_deg, self.last_imu_pitch_deg);
            }
        } else {
            self.pointer.set_enabled(false);
            self.last_app_hovered = None;
        }
    }

    fn end_handoff_if_active(&mut self) -> bool {
        let was_active = self.sys.handoff_active;
        self.sys.handoff_active = false;
        self.handoff_paused_by_phone = false;
        self.handoff_app = None;
        if was_active {
            self.push_outbound(ShellOutbound::HandoffEndedByGlasses);
        }
        was_active
    }

    /// Advance the software wall-clock (`hour`, `minute`, `second`, calendar date, `weekday`)
    /// and shell uptime counter by an arbitrary unclamped duration `elapsed_s` (seconds),
    /// separate from physics [`Self::tick`].
    ///
    /// Firmware should call this after waking from deep sleep or long idle waits (where the
    /// `dt_s` passed to [`Self::tick`] is clamped for spring stability) so the displayed wall
    /// clock never falls behind real elapsed time.
    pub fn advance_clock(&mut self, elapsed_s: f32) {
        if !elapsed_s.is_finite() || elapsed_s <= 0.0 {
            return;
        }
        if !self.now_given {
            self.sys.now_ms = self.sys.now_ms.wrapping_add(libm::roundf(elapsed_s * 1000.0) as u32);
        }
        // Counted here, in real time: `tick` is handed at most 0.3 s a call however long the
        // display loop slept, and the rest of the time arrives through this function.
        if self.power_state == PowerState::Active {
            self.active_idle_s = (self.active_idle_s + elapsed_s).min(ACTIVE_IDLE_SLEEP_S * 2.0);
        }
        let total = (self.clock_frac_s as f64) + (elapsed_s as f64);
        const MAX_ADVANCE_SECS: f64 = 3_153_600_000.0; // 100 years safety cap
        let whole_secs = if total >= MAX_ADVANCE_SECS {
            MAX_ADVANCE_SECS as u64
        } else {
            libm::floor(total) as u64
        };
        self.clock_frac_s = if total >= MAX_ADVANCE_SECS {
            0.0
        } else {
            (total - (whole_secs as f64)) as f32
        };
        if whole_secs == 0 {
            return;
        }

        self.uptime_secs = self.uptime_secs.saturating_add(whole_secs);
        if self.clock_given {
            return;
        }

        let total_sec = (self.sys.second as u64) + whole_secs;
        self.sys.second = (total_sec % 60) as u8;
        let carry_min = total_sec / 60;
        if carry_min == 0 {
            return;
        }

        let total_min = (self.sys.minute as u64) + carry_min;
        self.sys.minute = (total_min % 60) as u8;
        let carry_hour = total_min / 60;
        if carry_hour == 0 {
            return;
        }

        let total_hour = (self.sys.hour as u64) + carry_hour;
        self.sys.hour = (total_hour % 24) as u8;
        let carry_days = total_hour / 24;
        if carry_days == 0 {
            return;
        }

        if self.sys.weekday > 0 {
            let wd0 = (self.sys.weekday - 1) as u64;
            self.sys.weekday = ((wd0 + carry_days) % 7) as u8 + 1;
        }
        let days_to_add = carry_days.min(36_500);
        for _ in 0..days_to_add {
            let dim = days_in_month(self.sys.year, self.sys.month);
            if self.sys.day < dim {
                self.sys.day += 1;
            } else {
                self.sys.day = 1;
                if self.sys.month < 12 {
                    self.sys.month += 1;
                } else {
                    self.sys.month = 1;
                    self.sys.year = self.sys.year.saturating_add(1);
                }
            }
        }
    }

    fn emit_status(&mut self) {
        let status = self.glasses_status();
        self.push_outbound(ShellOutbound::PushGlassesStatus(status));
    }

    #[inline(never)]
    fn push_outbound(&mut self, event: ShellOutbound) {
        if self.outbound.is_full() {
            // Drop oldest status update to keep queue fresh if firmware fell behind.
            let _ = self.outbound.remove(0);
        }
        let _ = self.outbound.push(event);
    }
}

#[inline]
const fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

#[inline]
const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}
