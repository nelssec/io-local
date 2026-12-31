#![cfg_attr(not(test), no_std)]
//! Unified Application SDK contract for io-local.
//!
//! Every built-in OS application (`io-local-app-hub`, `io-local-app-nav`, `io-local-app-hosted`,
//! `io-local-app-music`, `io-local-app-settings`) lives in its own crate and implements
//! [`IoLocalApp`], depending only on backend-agnostic primitives (`io-local-ui`, `io-local-anim`,
//! `io-local-icons`, `io-local-protocol`) so the exact same code runs on Cortex-M55 + GC265
//! and on the PC 60 fps desktop simulator.

use heapless::{String, Vec};
use io_local_anim::DefaultAnimBank;
use io_local_icons::Icon;
use io_local_protocol::{AppPayload, HostedReply, PrompterWhere};
use io_local_protocol::music::MusicControl;
use io_local_protocol::notify::{NotificationToast, NotifyAppKind};
use io_local_protocol::system::{EyeFit, WakeMode};
use io_local_ui::{HitTable, RenderBackend, StateHasher, StereoPainter, WidgetId};

pub mod alarms;
pub mod clock;
pub mod edge;
pub mod tilt;

/// Stable identifier of every built-in io-local application.
///
/// Discriminants match `GlassesStatus.active_app` in `io-local-protocol`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AppId {
    /// The app menu: a row of the apps, chosen by turning the head or the crown.
    #[default]
    Hub = 0,
    /// Amap 3D vector & light-disturbance navigation.
    Nav = 1,
    // 2 was the Reader, taken out on 29 December 2026. It is not to be used again.
    /// QQ Music spring-scrolled char-by-char gradient lyrics & playback control.
    Music = 3,
    /// Virtual large-screen system settings.
    Settings = 4,
    /// Relay-powered dashboard, captions, logs and assistant.
    Dashboard = 5,
    /// Apps that run on the phone: the list of them, and the screen of the open one.
    Hosted = 6,
    /// The teleprompter: scripts from the phone, kept on the glasses.
    Prompter = 7,
}

impl AppId {
    /// Places in a table with one for each number an app has: numbers taken out leave a gap, so
    /// this is more than `ALL.len()`.
    pub const PLACES: usize = Self::Prompter as usize + 1;

    pub const ALL: [AppId; 7] = [
        AppId::Hub,
        AppId::Nav,
        AppId::Music,
        AppId::Settings,
        AppId::Dashboard,
        AppId::Hosted,
        AppId::Prompter,
    ];

    #[inline]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Hub),
            1 => Some(Self::Nav),
            3 => Some(Self::Music),
            4 => Some(Self::Settings),
            5 => Some(Self::Dashboard),
            6 => Some(Self::Hosted),
            7 => Some(Self::Prompter),
            _ => None,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hub => "Home",
            Self::Nav => "Nav",
            Self::Music => "Music",
            Self::Settings => "Settings",
            Self::Dashboard => "Dashboard",
            Self::Hosted => "Apps",
            Self::Prompter => "Prompter",
        }
    }

    #[inline]
    pub const fn icon(self) -> Icon {
        match self {
            Self::Hub => Icon::AppHome,
            Self::Nav => Icon::AppNav,
            Self::Music => Icon::AppMusic,
            Self::Settings => Icon::AppSettings,
            Self::Dashboard => Icon::AppHome,
            Self::Hosted => Icon::AppHome,
            Self::Prompter => Icon::AppHome,
        }
    }
}

/// Capabilities & power-saving render hints advertised by an active [`IoLocalApp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppCapabilities {
    /// Whether this app wants the subpixel radial IMU pointer active.
    ///
    /// By default nothing enables the pointer;
    /// apps opt in selectively as needed.
    pub imu_pointer: bool,
    /// Whether head orientation changes (`ImuMotion`) affect visual layout or scrolling
    /// (e.g., Spatial Hub, Settings list, 3D Nav parallax).
    pub uses_imu_spatial: bool,
    /// Whether the app currently has live continuous motion requiring periodic redraws
    /// (e.g., 3D nav advancing, music playing lyrics).
    /// Returning `false` allows the OS to gate GPU & display clocks to zero power!
    pub continuous_render: bool,
    /// Whether a quick downward nod gesture should be delivered as `NodConfirm`.
    pub allow_nod_confirm: bool,
}

/// Unified input events routed from `io-local-shell` to the active [`IoLocalApp`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppInput {
    /// Optical crown rotated by signed detents (`<0` prev/up, `>0` next/down).
    CrownRotate(i16),
    /// Short crown press ("confirm").
    CrownPress,
    /// Temple side tap detected by IMU high-pass impulse detector.
    TempleTap,
    /// Contextual nod confirmation (only delivered when `allow_nod_confirm` is true).
    NodConfirm,
    /// The head came up briskly: only while an app that asked for it is in front.
    GlanceUp,
    /// Click on a hit-tested interactive widget when `imu_pointer` is enabled.
    PointerClick(WidgetId),
    /// Currently hovered hit-tested widget (or `None`) when `imu_pointer` is enabled.
    PointerHover(Option<WidgetId>),
    /// Continuous 3DoF head orientation & rates (delivered while screen is active).
    ImuMotion {
        yaw_deg: f32,
        pitch_deg: f32,
        roll_deg: f32,
        yaw_rate_dps: f32,
        pitch_rate_dps: f32,
        dt_s: f32,
    },
}

/// Less light than this on the sensor is the dark.
pub const DARK_LUX: u16 = 20;
/// A chosen brightness up to this (a third) is that of someone in the dark, or who wants it dim.
pub const DIM_LEVEL: u8 = 85;

impl SystemSnapshot {
    /// Maps are drawn dim: it is dark, or the brightness was set low. The light is told when it
    /// gets dark and when it no longer is, not with every reading.
    pub fn night(&self) -> bool {
        self.ambient_lux < DARK_LUX || self.brightness <= DIM_LEVEL
    }
}

/// Read-only system telemetry & preference snapshot visible to every app.
#[derive(Debug, Clone)]
pub struct SystemSnapshot {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// 1 = Monday .. 7 = Sunday (0 = unknown).
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// The time is known. Until it is, all of the above is 0 and a clock shows "--:--".
    pub clock_known: bool,
    /// The next alarm within a day, and one that nobody answered, in minutes after midnight.
    pub alarm_next: Option<u16>,
    pub alarm_missed: Option<u16>,

    pub battery_left_pct: u8,
    pub battery_right_pct: u8,
    pub phone_battery_pct: u8,
    pub phone_charging: bool,

    pub ble_connected: bool,
    pub temple_open: bool,
    pub ambient_lux: u16,

    /// Unread notification icons surfaced on Glance status bar.
    pub unread_count: u8,
    pub unread_apps: [NotifyAppKind; 4],

    /// User preferences synced between Glasses Settings and Companion App.
    pub wake_mode: WakeMode,
    /// `0` = Near 1.5m, `1` = Med 2.5m, `2` = Far 5.0m.
    pub distance_preset: u8,
    /// `0..=255` panel brightness level; [`BRIGHTNESS_AUTO`] is "Auto".
    pub brightness: u8,
    /// `0..=160` stereo parallax intensity percentage (100 = 1.0x).
    pub parallax_pct: u8,
    /// Ultra-clean light-disturbance home clock mode.
    pub light_home: bool,
    /// `0` = Low, `1` = Medium, `2` = High temple tap sensitivity.
    pub tap_sensitivity: u8,
    /// Auto-wake pitch threshold angle in degrees (0..=60).
    pub wake_angle_deg: u8,
    /// Top-left real-time FPS / GPU / Atlas / IMU debug overlay toggle.
    pub debug_hud: bool,
    /// Live captions preference synchronized by the clean-room companion.
    pub captions_enabled: bool,
    /// Live translation preference synchronized by the clean-room companion.
    pub translation_enabled: bool,
    /// Top panel row of the picture, `0..=60`.
    pub picture_row: u8,
    /// The brightness does not follow the light, until "Auto" is chosen.
    pub brightness_fixed: bool,
    /// "Look around": turning the head on the resting dashboard brings what is beside it into
    /// view. On as it comes; the wearer can switch it off, and that is remembered.
    pub look_around: bool,
    /// "Hold to open": in the app menu, resting the head on an item opens it with nothing
    /// pressed. Off unless the wearer switches it on.
    pub dwell_open: bool,
    /// "Motion": true (as it comes) is Full, false is Reduced: things change at once.
    pub motion_full: bool,
    /// "Factory depth": the two eyes' pictures are set as the factory measured this pair. Off
    /// as it comes: then by the fixed steps every pair has.
    pub factory_depth: bool,
    /// How far the crown is turned for one step: `0` Light, `1` Medium (as it comes), `2` Firm.
    pub crown_level: u8,
    /// "Extra memory": its clock is kept on, for apps to use it. On as it comes.
    pub extra_memory: bool,
    /// How that stands: 0 off, 1 ready, 2 not now, 3 switched off by itself, 4 in use by the
    /// test from Lens's Maintenance, 16 and up not available (`io_local_hal::psram_keep::Keep::note`).
    pub extra_memory_note: u8,
    /// How this wearer's two pictures are lined up, as shown now (not yet kept while the page
    /// for it is open).
    pub eyes: EyeFit,
    /// There are coding agents to show: the phone's relay has the program that runs them. Off as
    /// it comes, told by the phone and saved. Without it nothing leads to the dashboard's Agents
    /// page. The app menu looks at it only as it opens.
    pub agents: bool,
    /// Whether things move now: the setting, and Reduced whatever it says while the wearer
    /// walks or the battery is low. The shell keeps this; apps only read it.
    pub motion: io_local_ui::motion::MotionPolicy,
    /// How loud the speech the microphone hears now is, 1 to 255; 0 when it hears none (or
    /// is not listening). For the listening mark only.
    pub speech_level: u8,
    /// The way the head faces, whole degrees right of north, while the compass is set up and
    /// was read in the last three seconds (it is read only with the display on); `None`
    /// otherwise. `compass_true`: from true north (the phone has sent the declination), else
    /// from magnetic north. `compass_set_up`: the set-up has been done, heading or not.
    pub compass_deg: Option<u16>,
    pub compass_true: bool,
    pub compass_set_up: bool,
    /// Set only for the `on_enter` of the dashboard app when the app menu opened it at a view
    /// ([`ShellCmd::OpenDashboard`]); `None` at every other time, and then the dashboard
    /// comes up as it always has.
    pub launch_view: Option<DashboardView>,
    /// Apps that move with the head hold still: a banner is on the display, or the display is
    /// only now coming on or changing apps. The shell keeps this; apps only read it.
    pub hold_still: bool,
    /// The dashboard that is home: 0 the built-in one, else the slot of one made in Lens (1 to
    /// 8); which slots are full, a bit each; and the name of the one that is home.
    pub dashboard: u8,
    pub dashboards: u8,
    pub dashboard_name: String<20>,
    /// About how many words of the graphics chip's command list what is drawn over the app will
    /// take: a banner, a panel. The shell keeps this; apps that can leave something out read it.
    pub words_above: u16,
    /// How far down from the top a banner covers everything now, in pixels.
    pub covered_px: u8,
    /// A copy of the picture is going to the phone (`io_local_protocol::mirror`): the shell puts
    /// a mark in the top right corner of whatever is shown.
    pub mirroring: bool,
    /// When the phone's alerts show, and how long a look lasts. Set in Lens and saved.
    pub alerts: io_local_protocol::alerts::AlertRules,
    /// What the wearer is doing that alerts can be held for (`io_local_protocol::alerts::HOLD_*`,
    /// but the mirror), put here just before a banner is given to the shell.
    pub doing: u8,
    /// Milliseconds of the glasses' own clock, right at each input and each tick, however long
    /// the display's loop slept before it. It comes round again after 49 days.
    pub now_ms: u32,
    /// `now_ms` when the crown last moved before this input, whatever that did: a turn that
    /// woke the display or went to a panel never reaches the app.
    pub crown_moved_ms: Option<u32>,
    /// The crown stood still before this click: it begins a turn. Only from a host whose crown
    /// says so (`ShellInput::CrownTurnBegins`).
    pub crown_new_turn: bool,

    /// Active ear-touch handoff projection state & hardware telemetry.
    pub handoff_active: bool,
    pub font_ready: bool,
    pub fps_x10: u16,

    /// Live render/hardware performance telemetry surfaced in the optional top-left Debug HUD.
    pub perf_build_us: u32,
    pub perf_gpu_us: u32,
    pub perf_pack_us: u32,
    pub perf_scan_us: u32,
    pub perf_draws: u16,
    pub perf_replayed: bool,
    pub perf_atlas_hits: u32,
    pub perf_atlas_misses: u32,
    pub perf_atlas_evicts: u32,
    pub imu_yaw_x10: i16,
    pub imu_pitch_x10: i16,

    /// An optional ultra-minimal live activity line for Glance / Hub footer.
    pub live_music_hint: String<64>,
}

impl Default for SystemSnapshot {
    fn default() -> Self {
        Self {
            year: 2026,
            month: 12,
            day: 20,
            weekday: 7,
            hour: 18,
            minute: 47,
            second: 0,
            clock_known: true,
            alarm_next: None,
            alarm_missed: None,
            battery_left_pct: 82,
            battery_right_pct: 80,
            phone_battery_pct: 74,
            phone_charging: false,
            ble_connected: false,
            temple_open: true,
            ambient_lux: 220,
            unread_count: 0,
            unread_apps: [NotifyAppKind::Generic; 4],
            wake_mode: WakeMode::HeadUp,
            distance_preset: 1,
            brightness: BRIGHTNESS_AUTO,
            parallax_pct: 100,
            light_home: false,
            tap_sensitivity: 1,
            wake_angle_deg: 19,
            debug_hud: false,
            captions_enabled: true,
            translation_enabled: true,
            picture_row: 60,
            brightness_fixed: false,
            look_around: true,
            dwell_open: false,
            motion_full: true,
            factory_depth: false,
            crown_level: 1,
            extra_memory: true,
            extra_memory_note: 0,
            eyes: EyeFit { left: 0, right: 0, closer: 0 },
            agents: false,
            motion: io_local_ui::motion::MotionPolicy::Full,
            speech_level: 0,
            compass_deg: None,
            compass_true: false,
            compass_set_up: false,
            launch_view: None,
            hold_still: false,
            dashboard: 0,
            dashboards: 0,
            dashboard_name: String::new(),
            words_above: 0,
            covered_px: 0,
            mirroring: false,
            alerts: io_local_protocol::alerts::AlertRules::DEFAULT,
            doing: 0,
            now_ms: 0,
            crown_moved_ms: None,
            crown_new_turn: false,
            handoff_active: false,
            font_ready: false,
            fps_x10: 600,
            perf_build_us: 0,
            perf_gpu_us: 0,
            perf_pack_us: 0,
            perf_scan_us: 0,
            perf_draws: 0,
            perf_replayed: true,
            perf_atlas_hits: 0,
            perf_atlas_misses: 0,
            perf_atlas_evicts: 0,
            imu_yaw_x10: 0,
            imu_pitch_x10: 0,
            live_music_hint: String::new(),
        }
    }
}

impl SystemSnapshot {
    #[inline]
    pub const fn weekday_zh(&self) -> &'static str {
        match self.weekday {
            1 => "Mon",
            2 => "Tue",
            3 => "Wed",
            4 => "Thu",
            5 => "Fri",
            6 => "Sat",
            7 => "Sun",
            _ => "",
        }
    }

    #[inline]
    pub const fn distance_label(&self) -> &'static str {
        match self.distance_preset {
            0 => "1.5m",
            2 => "5.0m",
            _ => "2.5m",
        }
    }

    #[inline]
    pub const fn wake_mode_label(&self) -> &'static str {
        match self.wake_mode {
            WakeMode::Off => "Off",
            WakeMode::HeadUp => "Head-up wake",
            WakeMode::HeadDown => "Head-down wake",
        }
    }

    #[inline]
    pub const fn tap_sensitivity_label(&self) -> &'static str {
        match self.tap_sensitivity {
            0 => "Low (firm taps)",
            2 => "High (light taps)",
            _ => "Medium (default)",
        }
    }

    #[inline]
    pub fn parallax_scale(&self) -> f32 {
        (self.parallax_pct as f32) * 0.01
    }

    /// Hash fields that commonly appear in status bars / app headers for `DirtyTracker`.
    pub fn hash_clock_and_power(&self, h: &mut StateHasher) {
        h.write_bool(self.clock_known);
        h.write_u8(self.hour);
        h.write_u8(self.minute);
        h.write_u8(self.day);
        h.write_u8(self.weekday);
        h.write_u8(self.battery_left_pct);
        h.write_u8(self.battery_right_pct);
        h.write_u8(self.phone_battery_pct);
        h.write_bool(self.ble_connected);
        h.write_u8(self.unread_count);
    }
}

/// The brightness that stands for "Auto": the level as it comes. The display follows the light
/// around it at once, and around any other level a few seconds after it was chosen, unless that is
/// to hold (`SystemSnapshot::brightness_fixed`).
pub const BRIGHTNESS_AUTO: u8 = 210;
/// Brightness for each step of the crown, and the darkest it goes to.
pub const BRIGHTNESS_STEP: i16 = 15;
pub const BRIGHTNESS_LEAST: i16 = 15;

/// Brightness after `steps` of the crown. Up from the brightest is Auto, the end of the row;
/// down from Auto goes on from its own level, so that nobody is dazzled on the way.
pub fn step_brightness(level: u8, steps: i16) -> u8 {
    if steps == 0 || (level == BRIGHTNESS_AUTO || level == u8::MAX) && steps > 0 {
        return if steps > 0 { BRIGHTNESS_AUTO } else { level };
    }
    let next = (level as i16).saturating_add(steps.saturating_mul(BRIGHTNESS_STEP)).clamp(BRIGHTNESS_LEAST, 255) as u8;
    // On the way past, not Auto by chance.
    if next == BRIGHTNESS_AUTO { next.saturating_add_signed(steps.signum() as i8) } else { next }
}

/// Brightness as it is said: "Auto" or "70%".
pub fn write_brightness(level: u8, out: &mut impl core::fmt::Write) {
    let _ = if level == BRIGHTNESS_AUTO { out.write_str("Auto") } else { write!(out, "{}%", (level as u16 * 100 + 127) / 255) };
}

/// Settings mutations emitted by Settings App.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingDelta {
    CycleWakeMode,
    SetWakeMode(WakeMode),
    CycleDistancePreset,
    SetDistancePreset(u8),
    SetBrightness(u8),
    /// Line the two eyes' pictures up so, for now: it goes back when Settings is left.
    SetEyes(EyeFit),
    /// Keep them as they now are.
    KeepEyes,
    CycleParallax,
    SetParallaxPct(u8),
    ToggleLightHome,
    ToggleLookAround,
    ToggleDwellOpen,
    ToggleMotion,
    ToggleFactoryDepth,
    ToggleExtraMemory,
    SetCrownLevel(u8),
    /// Which dashboard is home, as `SystemSnapshot::dashboard`.
    SetDashboard(u8),
    ToggleDebugHud,
    SetDebugHud(bool),
    CycleTapSensitivity,
    SetTapSensitivity(u8),
    StepWakeAngle(i8),
    RequestStockRollback,
}

/// The views of the dashboard app that the app menu can open directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DashboardView {
    Todos,
    Live,
    Agents,
    /// Today: the agenda and the meetings written up.
    Day,
    /// A question asked out loud, and the last answer.
    Ask,
    /// Speech in another language, in English.
    Translate,
    /// The notification whose banner has this number, opened: what a turn on its banner does.
    Notice(u32),
}

/// Commands an [`IoLocalApp`] emits back to `io-local-shell`.
#[derive(Debug, Clone)]
pub enum ShellCmd {
    /// Launch another app with a spatial zoom anchor `(x, y)` in viewport coordinates.
    OpenApp {
        app: AppId,
        anchor: (f32, f32),
    },
    /// Open the app menu (`AppId::Hub`) over the app that asks: what a press of the crown on
    /// the resting dashboard does.
    OpenMenu,
    /// Open the dashboard app at one of its views. The shell puts the view in
    /// [`SystemSnapshot::launch_view`] for the `on_enter` it then gives the dashboard.
    OpenDashboard(DashboardView),
    /// Exit the current app and return to the home app (the app menu if none is set).
    CloseApp,
    /// Immediately power down displays and enter sleep.
    SleepNow,
    /// Apply a system setting change (and mirror to Companion App if connected).
    UpdateSetting(SettingDelta),
    /// Push a playback control command to the phone (QQ Music / MediaSession).
    SendMusicControl(MusicControl),
    /// Tell the phone what the wearer did in the dashboard (mark done, reply, speak...).
    SendDashboardAction(DashboardAction),
    /// Tell the phone about the hosted app: opened, the crown, what is on the display.
    SendHosted(HostedReply),
    /// Tell the phone where the teleprompter is.
    SendPrompter(PrompterWhere),
    /// Press one of the two buttons a notification has on the phone. `uid` is the phone's number for it.
    PressNotification { uid: u32, positive: bool },
    /// Have the phone send ready reply `index`, of those it gave under the number `tag`, to whoever
    /// notification `uid` is from.
    Reply { uid: u32, index: u8, tag: u8 },
    /// Surface a brief top-level preview notification toast.
    ShowToast(NotificationToast),
    /// Update background Glance/Hub summary hint for Music.
    SetLiveMusicHint(String<64>),
}

/// What the wearer did in the dashboard. The phone acts on it; the glasses only report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashboardActionKind {
    /// The dashboard was opened: send everything again.
    Refresh,
    /// To-do `index` is done.
    TodoDone,
    /// Agent `index` was opened: send what it last said.
    AgentOpen,
    /// Send one-press answer `arg` to agent `index`.
    AgentReply,
    /// Start listening on the phone. `arg` 0 is a question for the assistant, 1 a prompt for agent `index`.
    Listen,
    /// Stop listening and transcribe what was said.
    StopListening,
    /// Send the dictated text.
    SendDraft,
    /// Throw the dictated text away, or cancel listening.
    DiscardDraft,
    /// Live translation on (`arg` 1) or off (`arg` 0).
    Translate,
    /// Keep and send nothing that is heard for `arg` minutes; `arg` 0 ends that now.
    Pause,
    /// Answer what agent `index` is waiting on. `arg` is the number the phone gave what it asked
    /// (0-63) times four, plus the answer: 0 yes, 1 continue, 2 no, 3 stop.
    AgentApprove,
    /// A to-do ticked off while the phone was away. `index`, `rev` and `arg` are the bytes of its tag.
    TodoLate,
    /// The Navigation page is in front with the display on (`arg` 1), said again every
    /// 20 seconds, or no longer (0): only meanwhile does the phone send where the wearer is. 3 is
    /// the driving screen on the dashboard in its place: with either the speed goes along. 2 is
    /// not a page but a press: on foot from now on, or in a car; 4 ends the route, and 5 starts one to the place
    /// `index` of those found. `index` says what
    /// a page shows: 1 the map, 2 the speed and the bends, 3 the road ahead (0, from older firmware, the map).
    Map,
    /// A reply menu was opened: send the ready replies under the number `arg`.
    ReplyOpen,
}

impl DashboardActionKind {
    /// The name this action has on the wire.
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Refresh => "refresh",
            Self::TodoDone => "todoDone",
            Self::AgentOpen => "agentOpen",
            Self::AgentReply => "agentReply",
            Self::Listen => "listen",
            Self::StopListening => "stopListening",
            Self::SendDraft => "sendDraft",
            Self::DiscardDraft => "discardDraft",
            Self::Translate => "translate",
            Self::Pause => "pause",
            Self::AgentApprove => "approve",
            Self::TodoLate => "todoLate",
            Self::Map => "map",
            Self::ReplyOpen => "replyOpen",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DashboardAction {
    pub kind: DashboardActionKind,
    pub index: u8,
    /// Revision of the list `index` points into, as the phone last sent it.
    pub rev: u8,
    pub arg: u8,
}

/// The number of a banner the glasses put up themselves (a timer that has run out), not one for a
/// phone notification: it is not counted as unread, and a press of the crown puts it away.
pub const OWN_TOAST_ID: u32 = 0x5449_4D45;

/// Fixed-capacity command queue passed into [`IoLocalApp`] callbacks.
pub type ShellCmdQueue = Vec<ShellCmd, 4>;

/// Core application trait implemented by every standalone app crate in `crates/apps/*`.
pub trait IoLocalApp {
    /// Stable app identifier.
    fn id(&self) -> AppId;

    /// Current interaction & power-saving capabilities.
    fn capabilities(&self) -> AppCapabilities;

    /// Called once when this app becomes the active foreground app.
    fn on_enter(&mut self, _sys: &SystemSnapshot) {}

    /// Called once when leaving this app.
    fn on_exit(&mut self) {}

    /// Handle hardware input, gestures, pointer click, or IMU motion.
    fn on_input(
        &mut self,
        input: AppInput,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    );

    /// Handle inbound BLE application payloads decoded by `io-local-protocol`.
    fn on_protocol(
        &mut self,
        _payload: &AppPayload,
        _sys: &SystemSnapshot,
        _cmds: &mut ShellCmdQueue,
    ) {
    }

    /// Periodic time step (`dt_s` in seconds) for app-local timers/scrolls/simulations.
    fn tick(
        &mut self,
        _dt_s: f32,
        _sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _cmds: &mut ShellCmdQueue,
    ) {
    }

    /// Whether the display should stay on although the wearer has not touched anything, because
    /// what is on it is being followed: a route, a translation, speech being taken down.
    fn stays_awake(&self) -> bool {
        false
    }

    /// A long press while this app is the home screen: go back to its first screen. `false` if
    /// it is already there, and the long press then puts the display to sleep.
    fn go_home(&mut self, _sys: &SystemSnapshot, _cmds: &mut ShellCmdQueue) -> bool {
        false
    }

    /// A long press while this app is the home screen, before [`Self::go_home`]: `true` if the
    /// page in front has a use of its own for it, which it has then been put to. Any other app is
    /// only told, before it is closed.
    fn held(&mut self) -> bool {
        false
    }

    /// What a long press would do now while this app is the home screen, for the ring that is shown
    /// meanwhile. Changes nothing, and must agree with [`Self::held`] and [`Self::go_home`].
    fn hold_use(&self) -> HoldUse {
        HoldUse::Sleep
    }

    /// Whether what a press of the crown would do now stays done: something is sent, or done for
    /// good. The press acts at once all the same, but is never taken back, and a second one within
    /// a third of a second does nothing. Only in Settings, where two presses leave, it waits until it
    /// is known that no second one follows.
    fn press_stays(&self, _sys: &SystemSnapshot) -> bool {
        true
    }

    /// The press just acted on was the first of a double press, which means something else:
    /// put things back as they were before it. The app is still the one on the display.
    /// Called only after a press for which [`Self::press_stays`] was false.
    fn undo_press(&mut self) {}

    /// Whether two taps on the temple mark the moment now. Only for an app in which one tap does
    /// nothing, for each of the two is delivered as a [`AppInput::TempleTap`] all the same.
    fn takes_mark(&self) -> bool {
        false
    }

    /// Contribute visible app state into `hasher` so `DirtyTracker` skips redundant frames
    /// and sleeps GPU/display clocks whenever nothing on screen has changed.
    fn state_hash(&self, hasher: &mut StateHasher);

    /// Render the app into `painter` using `anim` for nonlinear springs/transitions
    /// and registering any clickable pointer regions into `hits`.
    fn render<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        hits: &mut HitTable<32>,
    );
}

/// What a long press would do now in the app that is the home screen: see [`IoLocalApp::hold_use`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HoldUse {
    /// Nothing of the app's own: the display goes off.
    #[default]
    Sleep,
    /// Back to the app's first screen.
    FirstScreen,
    /// The conversation in front is forgotten and a new one begun.
    NewTopic,
    /// The list of notifications in front is emptied.
    ClearAll,
}

/// Static dispatch registry implemented by the OS assembler (`io-local-firmware` / `io-local-desktop-sim`)
/// to expose all independent app crates to `io-local-shell` with zero dynamic allocation or trait-object overhead.
pub trait AppRegistry {
    fn capabilities(&self, id: AppId) -> AppCapabilities;
    /// See [`IoLocalApp::stays_awake`].
    fn stays_awake(&self, _id: AppId) -> bool {
        false
    }
    /// See [`IoLocalApp::go_home`].
    fn go_home(&mut self, _id: AppId, _sys: &SystemSnapshot, _cmds: &mut ShellCmdQueue) -> bool {
        false
    }
    /// See [`IoLocalApp::held`].
    fn held(&mut self, _id: AppId) -> bool {
        false
    }
    /// See [`IoLocalApp::hold_use`].
    fn hold_use(&self, _id: AppId) -> HoldUse {
        HoldUse::Sleep
    }
    /// The longest the open app may be left before its next [`Self::tick`], in milliseconds,
    /// when it keeps time of its own with nothing moving on the display. `None`: any time.
    fn look_in_ms(&self, _id: AppId) -> Option<u32> {
        None
    }
    /// See [`IoLocalApp::press_stays`].
    fn press_stays(&self, _id: AppId, _sys: &SystemSnapshot) -> bool {
        true
    }
    /// Which page that lives on the phone's position the app shows ([`DashboardActionKind::Map`]), and from
    /// the fifth bit on what of it: 1 the map, 2 the speed and the bends without one, 3 the map as the
    /// road ahead.
    fn map_page(&self, id: AppId) -> u8 {
        (id == AppId::Nav) as u8
    }
    /// See [`IoLocalApp::undo_press`].
    fn undo_press(&mut self, _id: AppId) {}
    /// See [`IoLocalApp::takes_mark`].
    fn takes_mark(&self, _id: AppId) -> bool {
        false
    }
    fn on_enter(&mut self, id: AppId, sys: &SystemSnapshot);
    fn on_exit(&mut self, id: AppId);
    fn on_input(
        &mut self,
        id: AppId,
        input: AppInput,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    );
    /// Route an inbound `0xF1` protocol payload to its owning app (even when running in background!).
    fn on_protocol(&mut self, payload: &AppPayload, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue);
    fn tick(
        &mut self,
        id: AppId,
        dt_s: f32,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    );
    fn state_hash(&self, id: AppId, hasher: &mut StateHasher);
    fn render<B: RenderBackend>(
        &mut self,
        id: AppId,
        painter: &mut StereoPainter<'_, B>,
        sys: &SystemSnapshot,
        anim: &mut DefaultAnimBank,
        hits: &mut HitTable<32>,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_roundtrips_and_metadata_valid() {
        for app in AppId::ALL {
            assert_eq!(AppId::from_u8(app.as_u8()), Some(app));
            assert!((app.as_u8() as usize) < AppId::PLACES);
            assert!(!app.label().is_empty());
        }
        assert_eq!(AppId::from_u8(2), None, "the Reader's, not used again");
        assert_eq!(AppId::from_u8(99), None);
    }

    #[test]
    fn the_switches_come_as_the_wearer_uses_them() {
        let sys = SystemSnapshot::default();
        // Look around on and motion full: what the glasses are worn with every day.
        assert!(sys.look_around && sys.motion_full);
        assert_eq!(sys.motion, io_local_ui::motion::MotionPolicy::Full);
        // Opening by resting the head, the quiet home and the read-out in the corner: off.
        assert!(!sys.dwell_open && !sys.light_home && !sys.debug_hud);
    }

    #[test]
    fn system_snapshot_defaults_and_labels() {
        let sys = SystemSnapshot::default();
        assert_eq!(sys.distance_label(), "2.5m");
        assert_eq!(sys.wake_mode_label(), "Head-up wake");
        assert_eq!(sys.weekday_zh(), "Sun");
        assert!((sys.parallax_scale() - 1.0).abs() < 1e-6);
    }
}
