#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Settings (`AppId::Settings`): a list of large rows in the manner of the app menu.
//!
//! - A rail at the left with a stop for each row in view and a caret that follows the head;
//!   the chosen row stands in corner brackets at peak brightness, one size up, with its
//!   value at the right.
//! - Rows are chosen by the pitch of the head (4 degrees a row, a dead zone of 1 degree, the
//!   same hysteresis as the menu and, as there, two rows at most from where the head last
//!   rested: [`io_local_app_sdk::tilt`]) and by steps of the crown.
//! - A press flips a switch at once, and opens a value that has more than two settings: while
//!   it is open the crown's steps change it, the head moves nothing, and a press closes it.
//! - Nothing opens or changes by resting on it, and a nod does nothing.

use core::fmt::Write as _;

use heapless::String;
use io_local_anim::DefaultAnimBank;
use io_local_app_sdk::tilt::{TiltConfig, TiltSelect, part};
use io_local_app_sdk::{
    AppCapabilities, AppId, AppInput, IoLocalApp, SettingDelta, ShellCmd, ShellCmdQueue,
    SystemSnapshot, step_brightness, write_brightness,
};
use io_local_protocol::system::{EyeFit, WakeMode};
use io_local_ui::motion::{Glide, MotionPolicy, Ms};
use io_local_ui::{
    HitTable, MenuIcon, RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, VIEWPORT_W,
    draw_menu_icon, draw_rail_stop, draw_round_brackets, luma,
};

/// How many rows the list has.
pub const SETTINGS_COUNT: usize = 17;
/// How many of them are in view at once.
pub const ROWS_IN_VIEW: usize = 4;

/// Degrees of pitch from one row to the next, the slack round each row's middle, and how many
/// rows the head reaches from where it last rested (eleven rows are 40 degrees: too far).
pub const LIST: TiltConfig = TiltConfig { deg_per_item: 4.0, dead_deg: 1.0, reach: 2 };

/// Parallax for each step of the crown while its value is open (`0..=160 %`).
pub const PARALLAX_CROWN_STEP: i16 = 10;

// The four brightness tiers of the design: 15, 11, 7 and 4 of the display's 15.
const PEAK: u8 = luma::BRIGHT;
const TEXT: u8 = luma::TEXT;
const QUIET: u8 = luma::DIM;
const TRACE: u8 = luma::SUBTLE;

const ROW_Y: f32 = 30.0;
const ROW_PITCH: f32 = 46.0;
const RAIL_X: f32 = 48.0;
const ICON_X: f32 = 90.0;
const LABEL_X: f32 = 118.0;
const RIGHT: f32 = 484.0;
const FOOT_Y: f32 = 209.0;
const EASE_TAU_S: f32 = 0.07;

/// Every row of the list, in the order shown.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingRow {
    /// Panel brightness, `0..=100 %`.
    Brightness = 0,
    /// How far away the picture is focused: 1.5, 2.5 or 5 m.
    DistancePreset = 1,
    /// "Look around": turning the head on the resting dashboard shows what is beside it.
    LookAround = 2,
    /// How light a tap on the temple counts.
    TapSensitivity = 3,
    /// Which movement of the head turns the display on.
    WakeMode = 4,
    /// "Hold to open": resting the head on an item of the app menu opens it.
    HoldToOpen = 5,
    /// The quiet home setting.
    LightHome = 6,
    /// How far apart the two eyes' pictures are drawn, `0..=160 %`.
    Parallax = 7,
    /// The corner read-out of frame rate and sensors.
    DebugHud = 8,
    /// "Motion": Full, things glide, fill and write themselves; Reduced, they change at once.
    Motion = 9,
    /// "Factory depth": the two eyes' pictures set as the factory measured this pair, not by
    /// the fixed steps every pair has.
    FactoryDepth = 10,
    /// How far the crown is turned for one step: Light, Medium or Firm.
    CrownFeel = 11,
    /// "Extra memory": its clock is kept on, at a small cost.
    ExtraMemory = 12,
    /// Which dashboard is home: the built-in one, or one of those made in Lens.
    Dashboard = 13,
    /// "Eye fit": a page with a test pattern, to line this wearer's two pictures up.
    EyeFit = 14,
    /// Batteries and link.
    AboutSystem = 15,
    /// Back to the stock firmware, after a second press.
    StockRollback = 16,
}

/// Alias for [`SettingRow`].
pub type SettingKind = SettingRow;

/// What a press does to a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// On or off: a press flips it.
    Switch,
    /// More than two settings: a press opens it for the crown.
    Value,
    /// Something of its own (About, Roll Back).
    Other,
}

impl SettingRow {
    pub const ALL: [Self; SETTINGS_COUNT] = [
        Self::Brightness,
        Self::DistancePreset,
        Self::LookAround,
        Self::TapSensitivity,
        Self::WakeMode,
        Self::HoldToOpen,
        Self::LightHome,
        Self::Parallax,
        Self::DebugHud,
        Self::Motion,
        Self::FactoryDepth,
        Self::CrownFeel,
        Self::ExtraMemory,
        Self::Dashboard,
        Self::EyeFit,
        Self::AboutSystem,
        Self::StockRollback,
    ];

    #[inline]
    pub const fn from_index(index: usize) -> Option<Self> {
        if index < SETTINGS_COUNT { Some(Self::ALL[index]) } else { None }
    }

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Brightness => "Brightness",
            Self::DistancePreset => "Focus",
            Self::LookAround => "Look Around",
            Self::TapSensitivity => "Sensitivity",
            Self::WakeMode => "Auto Wake",
            Self::HoldToOpen => "Hold to open",
            Self::LightHome => "Quiet Home",
            Self::Parallax => "Parallax",
            Self::DebugHud => "Debug HUD",
            Self::Motion => "Motion",
            Self::FactoryDepth => "Factory depth",
            Self::CrownFeel => "Crown",
            Self::ExtraMemory => "Extra memory",
            Self::Dashboard => "Dashboard",
            Self::EyeFit => "Eye fit",
            Self::AboutSystem => "About",
            Self::StockRollback => "Roll Back",
        }
    }

    #[inline]
    pub const fn icon(self) -> MenuIcon {
        match self {
            Self::Brightness => MenuIcon::Brightness,
            Self::DistancePreset => MenuIcon::Focus,
            Self::LookAround => MenuIcon::LookAround,
            Self::TapSensitivity => MenuIcon::Tap,
            Self::WakeMode => MenuIcon::Wake,
            Self::HoldToOpen => MenuIcon::Hold,
            Self::LightHome => MenuIcon::Quiet,
            Self::Parallax => MenuIcon::Parallax,
            Self::DebugHud => MenuIcon::Debug,
            Self::Motion => MenuIcon::Motion,
            Self::FactoryDepth => MenuIcon::Focus,
            Self::CrownFeel => MenuIcon::RollBack,
            Self::ExtraMemory => MenuIcon::Apps,
            Self::Dashboard => MenuIcon::Quiet,
            Self::EyeFit => MenuIcon::Parallax,
            Self::AboutSystem => MenuIcon::About,
            Self::StockRollback => MenuIcon::RollBack,
        }
    }

    #[inline]
    pub const fn kind(self) -> RowKind {
        match self {
            Self::LookAround
            | Self::HoldToOpen
            | Self::LightHome
            | Self::DebugHud
            | Self::Motion
            | Self::FactoryDepth
            | Self::ExtraMemory => RowKind::Switch,
            Self::Brightness
            | Self::DistancePreset
            | Self::TapSensitivity
            | Self::WakeMode
            | Self::Parallax
            | Self::CrownFeel
            | Self::Dashboard => RowKind::Value,
            Self::EyeFit | Self::AboutSystem | Self::StockRollback => RowKind::Other,
        }
    }

    /// How full the row's meter is, for the two rows that have one.
    fn meter(self, sys: &SystemSnapshot) -> Option<f32> {
        match self {
            Self::Brightness => Some(sys.brightness as f32 / 255.0),
            Self::Parallax => Some(sys.parallax_pct as f32 / 160.0),
            _ => None,
        }
    }
}

/// The values on show, kept so that [`IoLocalApp::state_hash`] can tell when one changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    wake_mode: WakeMode,
    distance_preset: u8,
    brightness: u8,
    parallax_pct: u8,
    light_home: bool,
    tap_sensitivity: u8,
    look_around: bool,
    dwell_open: bool,
    motion_full: bool,
    factory_depth: bool,
    crown_level: u8,
    extra_memory: bool,
    extra_memory_note: u8,
    dashboard: u8,
    dashboards: u8,
    /// Of the name of the one that is home, which comes a moment after its number.
    dashboard_name: u32,
    debug_hud: bool,
    ble_connected: bool,
    font_ready: bool,
    battery_left_pct: u8,
    battery_right_pct: u8,
    compass_deg: Option<u16>,
    compass_set_up: bool,
    eyes: EyeFit,
}

impl Shown {
    fn of(sys: &SystemSnapshot) -> Self {
        Self {
            wake_mode: sys.wake_mode,
            distance_preset: sys.distance_preset,
            brightness: sys.brightness,
            parallax_pct: sys.parallax_pct,
            light_home: sys.light_home,
            tap_sensitivity: sys.tap_sensitivity,
            look_around: sys.look_around,
            dwell_open: sys.dwell_open,
            motion_full: sys.motion_full,
            factory_depth: sys.factory_depth,
            crown_level: sys.crown_level,
            extra_memory: sys.extra_memory,
            extra_memory_note: sys.extra_memory_note,
            dashboard: sys.dashboard,
            dashboards: sys.dashboards,
            dashboard_name: sys.dashboard_name.bytes().fold(5381, |sum: u32, byte| sum.wrapping_mul(33) ^ byte as u32),
            debug_hud: sys.debug_hud,
            ble_connected: sys.ble_connected,
            font_ready: sys.font_ready,
            battery_left_pct: sys.battery_left_pct,
            battery_right_pct: sys.battery_right_pct,
            compass_deg: sys.compass_deg,
            compass_set_up: sys.compass_set_up,
            eyes: sys.eyes,
        }
    }
}

/// See the crate.
#[derive(Debug, Clone)]
pub struct SettingsApp {
    tilt: TiltSelect,
    /// The chosen row's value is open for the crown.
    editing: bool,
    /// Where the caret is drawn, in rows: the head's position, eased when it jumps.
    caret: f32,
    /// The first row in view, eased when the list moves.
    scroll: f32,
    /// Roll Back's two choices are open: Cancel, which is chosen as they open, and Roll back.
    rollback_armed: bool,
    /// "Roll back" is the one chosen.
    rollback_chosen: bool,
    /// Seconds the two choices have been left alone.
    rollback_idle_s: f32,
    about_show_ble: bool,
    /// The page of "Eye fit" is open, at the first, second or third of its values.
    fitting: Option<u8>,
    shown: Option<Shown>,
    /// Before the last press: the value open, Roll Back's choices open, its choice, what About
    /// showed, and the page of "Eye fit". See `undo_press`.
    before: (bool, bool, bool, bool, Option<u8>),
    /// Where the brackets are, in rows: they glide to the row chosen.
    mark: Glide,
    /// The time, in milliseconds since the app was made, for the glide.
    now: Ms,
    part_ms: f32,
    policy: MotionPolicy,
}

impl Default for SettingsApp {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

/// Seconds Roll Back's two choices stay open when left alone, before they close with
/// nothing done.
pub const ROLLBACK_IDLE_S: f32 = 8.0;

impl SettingsApp {
    pub const fn new() -> Self {
        Self {
            tilt: TiltSelect::new(LIST),
            editing: false,
            caret: 0.0,
            scroll: 0.0,
            rollback_armed: false,
            rollback_chosen: false,
            rollback_idle_s: 0.0,
            about_show_ble: false,
            fitting: None,
            shown: None,
            before: (false, false, false, false, None),
            mark: Glide::at(0.0),
            now: 0,
            part_ms: 0.0,
            policy: MotionPolicy::Full,
        }
    }

    #[inline]
    pub const fn selected_index(&self) -> usize {
        self.tilt.selected() as usize
    }

    #[inline]
    pub const fn selected_row(&self) -> SettingRow {
        SettingRow::ALL[self.tilt.selected() as usize]
    }

    /// The chosen row's value is open: the crown's steps change it.
    #[inline]
    pub const fn is_editing(&self) -> bool {
        self.editing
    }

    #[inline]
    pub const fn is_rollback_armed(&self) -> bool {
        self.rollback_armed
    }

    /// Roll Back's choices are open and "Roll back" is the one chosen: a press now does it.
    pub const fn is_rollback_chosen(&self) -> bool {
        self.rollback_armed && self.rollback_chosen
    }

    /// Which value of "Eye fit" the crown turns, if its page is open.
    pub const fn fitting(&self) -> Option<u8> {
        self.fitting
    }

    /// Put Roll Back's choices away with nothing done.
    fn cancel_rollback(&mut self) {
        self.rollback_armed = false;
        self.rollback_chosen = false;
        self.rollback_idle_s = 0.0;
    }

    /// The About row is showing the link, not the batteries.
    #[inline]
    pub const fn about_shows_ble(&self) -> bool {
        self.about_show_ble
    }

    /// The pitch model behind the list.
    pub const fn tilt(&self) -> &TiltSelect {
        &self.tilt
    }

    /// Choose `row`, as steps of the crown would.
    pub fn select_row(&mut self, row: SettingRow) {
        let moved = self.tilt.step(row.index() as i32 - self.selected_index() as i32);
        self.chose(moved);
    }

    /// The first row in view when the list has come to rest: the chosen row is second from
    /// the top wherever the ends of the list allow it.
    pub fn first_in_view(&self) -> usize {
        self.selected_index().saturating_sub(1).min(SETTINGS_COUNT - ROWS_IN_VIEW)
    }

    pub fn format_about_summary(sys: &SystemSnapshot, out: &mut String<80>) {
        out.clear();
        let font_label = if sys.font_ready { "CJK font" } else { "ASCII" };
        let ble_label = if sys.ble_connected { "BLE linked" } else { "BLE standby" };
        let _ = write!(out, "OS 0.5 - {font_label} - {ble_label} - Compass: ");
        // The heading only while the compass is being read; "true" once the phone has said
        // how far magnetic north is from true north here.
        match (sys.compass_set_up, sys.compass_deg) {
            (false, _) => {
                let _ = out.push_str("not set up");
            }
            (true, None) => {
                let _ = out.push_str("set up");
            }
            (true, Some(deg)) => {
                let _ = write!(out, "set up, {deg}\u{b0}{}", if sys.compass_true { " true" } else { "" });
            }
        }
    }

    #[inline]
    pub fn sync_snapshot(&mut self, sys: &SystemSnapshot) {
        self.shown = Some(Shown::of(sys));
    }

    fn chose(&mut self, moved: bool) {
        if moved {
            self.cancel_rollback();
            self.editing = false;
        }
    }

    fn easing(&self) -> bool {
        libm::fabsf(self.tilt.position() - self.caret) > 0.002
            || libm::fabsf(self.first_in_view() as f32 - self.scroll) > 0.002
            || self.mark.wants_frame(self.now)
    }

    /// Steps of the crown on a row whose value is open.
    fn adjust(&mut self, row: SettingRow, delta: i16, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        let setting = match row {
            SettingRow::Brightness => {
                let next = step_brightness(sys.brightness, delta);
                (next != sys.brightness).then_some(SettingDelta::SetBrightness(next))
            }
            SettingRow::Parallax => {
                let next = (sys.parallax_pct as i16 + delta.saturating_mul(PARALLAX_CROWN_STEP)).clamp(0, 160) as u8;
                (next != sys.parallax_pct).then_some(SettingDelta::SetParallaxPct(next))
            }
            SettingRow::DistancePreset => {
                let next = (sys.distance_preset as i16 + delta).clamp(0, 2) as u8;
                (next != sys.distance_preset).then_some(SettingDelta::SetDistancePreset(next))
            }
            SettingRow::TapSensitivity => {
                let next = (sys.tap_sensitivity as i16 + delta).clamp(0, 2) as u8;
                (next != sys.tap_sensitivity).then_some(SettingDelta::SetTapSensitivity(next))
            }
            SettingRow::CrownFeel => {
                let next = (sys.crown_level as i16).saturating_add(delta).clamp(0, 2) as u8;
                (next != sys.crown_level).then_some(SettingDelta::SetCrownLevel(next))
            }
            SettingRow::Dashboard => {
                // The built-in one and the full slots, in their order; it stops at both ends.
                let there = |slot: i16| slot == 0 || sys.dashboards & 1 << (slot - 1) != 0;
                let step = delta.signum();
                let mut at = sys.dashboard as i16;
                for _ in 0..delta.unsigned_abs().min(8) {
                    let mut next = at + step;
                    while (0..=8).contains(&next) && !there(next) {
                        next += step;
                    }
                    if (0..=8).contains(&next) {
                        at = next;
                    }
                }
                (at as u8 != sys.dashboard).then_some(SettingDelta::SetDashboard(at as u8))
            }
            SettingRow::WakeMode => {
                let now = match sys.wake_mode {
                    WakeMode::Off => 0i32,
                    WakeMode::HeadUp => 1,
                    WakeMode::HeadDown => 2,
                };
                let next = match (now + delta as i32).rem_euclid(3) {
                    0 => WakeMode::Off,
                    1 => WakeMode::HeadUp,
                    _ => WakeMode::HeadDown,
                };
                (next != sys.wake_mode).then_some(SettingDelta::SetWakeMode(next))
            }
            _ => None,
        };
        if let Some(setting) = setting {
            let _ = cmds.push(ShellCmd::UpdateSetting(setting));
        }
    }

    /// A press or a tap on the chosen row.
    fn press(&mut self, cmds: &mut ShellCmdQueue) {
        self.before = (self.editing, self.rollback_armed, self.rollback_chosen, self.about_show_ble, self.fitting);
        let setting = match self.selected_row() {
            SettingRow::LookAround => Some(SettingDelta::ToggleLookAround),
            SettingRow::HoldToOpen => Some(SettingDelta::ToggleDwellOpen),
            SettingRow::Motion => Some(SettingDelta::ToggleMotion),
            SettingRow::FactoryDepth => Some(SettingDelta::ToggleFactoryDepth),
            SettingRow::ExtraMemory => Some(SettingDelta::ToggleExtraMemory),
            SettingRow::LightHome => Some(SettingDelta::ToggleLightHome),
            SettingRow::DebugHud => Some(SettingDelta::ToggleDebugHud),
            SettingRow::EyeFit => {
                self.tilt.let_go();
                self.fitting = match self.fitting {
                    None => Some(0),
                    Some(at) if at < FIT_LAST => Some(at + 1),
                    Some(_) => None,
                };
                self.fitting.is_none().then_some(SettingDelta::KeepEyes)
            }
            SettingRow::AboutSystem => {
                self.about_show_ble = !self.about_show_ble;
                None
            }
            SettingRow::StockRollback if !self.rollback_armed => {
                // The first press only opens the two choices, with Cancel chosen.
                self.rollback_armed = true;
                self.rollback_chosen = false;
                self.rollback_idle_s = 0.0;
                self.tilt.let_go();
                None
            }
            SettingRow::StockRollback => {
                // The second does it only if the crown was turned to "Roll back" in between.
                let chosen = self.rollback_chosen;
                self.cancel_rollback();
                self.tilt.let_go();
                chosen.then_some(SettingDelta::RequestStockRollback)
            }
            SettingRow::Brightness
            | SettingRow::DistancePreset
            | SettingRow::TapSensitivity
            | SettingRow::WakeMode
            | SettingRow::Parallax
            | SettingRow::CrownFeel
            | SettingRow::Dashboard => {
                self.editing = !self.editing;
                // The head was free to move while the value was open: start from where it is.
                self.tilt.let_go();
                None
            }
        };
        if let Some(setting) = setting {
            let _ = cmds.push(ShellCmd::UpdateSetting(setting));
        }
    }

    fn value(&self, row: SettingRow, sys: &SystemSnapshot, out: &mut String<24>) {
        out.clear();
        let on_off = |on: bool| if on { "On" } else { "Off" };
        let word = match row {
            SettingRow::Brightness => {
                write_brightness(sys.brightness, out);
                return;
            }
            SettingRow::Parallax => {
                let _ = write!(out, "{}%", sys.parallax_pct);
                return;
            }
            SettingRow::AboutSystem if !self.about_show_ble => {
                let _ = write!(out, "L{} R{}", sys.battery_left_pct.min(100), sys.battery_right_pct.min(100));
                return;
            }
            SettingRow::EyeFit => if sys.eyes == EyeFit::default() { "As it comes" } else { "Set" },
            SettingRow::Dashboard if sys.dashboard == 0 => "Built in",
            SettingRow::Dashboard => sys.dashboard_name.as_str(),
            SettingRow::AboutSystem => {
                if sys.ble_connected { "Linked" } else { "Offline" }
            }
            SettingRow::DistancePreset => match sys.distance_preset {
                0 => "1.5 m",
                2 => "5 m",
                _ => "2.5 m",
            },
            SettingRow::TapSensitivity => match sys.tap_sensitivity {
                0 => "Low",
                2 => "High",
                _ => "Medium",
            },
            SettingRow::CrownFeel => match sys.crown_level {
                0 => "Light",
                2 => "Firm",
                _ => "Medium",
            },
            SettingRow::WakeMode => match sys.wake_mode {
                WakeMode::HeadUp => "Head up",
                WakeMode::HeadDown => "Head down",
                WakeMode::Off => "Off",
            },
            SettingRow::LookAround => on_off(sys.look_around),
            SettingRow::HoldToOpen => on_off(sys.dwell_open),
            SettingRow::DebugHud => on_off(sys.debug_hud),
            SettingRow::FactoryDepth => on_off(sys.factory_depth),
            SettingRow::ExtraMemory if sys.extra_memory && sys.extra_memory_note >= 16 => "Not available",
            SettingRow::ExtraMemory => on_off(sys.extra_memory),
            SettingRow::Motion => {
                if sys.motion_full { "Full" } else { "Reduced" }
            }
            SettingRow::LightHome => {
                if sys.light_home { "On" } else { "Standard" }
            }
            SettingRow::StockRollback => match (self.rollback_armed, self.rollback_chosen) {
                (false, _) => "Stock OS",
                (true, false) => "[Cancel]  Roll back",
                (true, true) => "Cancel  [Roll back]",
            },
        };
        let _ = out.push_str(word);
    }
}

/// The last of the three values of "Eye fit": its press saves them.
const FIT_LAST: u8 = 2;

/// The page of "Eye fit": the edge of what both eyes can always see, a cross in the middle, and
/// the value the crown turns. All of it lies at one depth, so that two crosses are never meant.
#[inline(never)]
fn render_fit<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, at: u8, eyes: EyeFit) {
    // Clear of the rows that an eye's picture may be moved off the display by.
    let (left, right, top, bottom) = (3.0, VIEWPORT_W - 3.0, EyeFit::MOST as f32 + 1.0, 219.0 - EyeFit::MOST as f32);
    painter.stroke_polyline(&[(left, top), (right, top), (right, bottom), (left, bottom)], 2.0, true, PEAK, 255);
    let (cx, cy) = (VIEWPORT_W / 2.0, 110.0);
    painter.stroke_line(cx - 44.0, cy, cx + 44.0, cy, 2.0, true, PEAK, 255);
    painter.stroke_line(cx, cy - 30.0, cx, cy + 30.0, 2.0, true, PEAK, 255);

    let (name, value, less, more) = match at {
        0 => ("Left eye", eyes.left, "up", "down"),
        1 => ("Right eye", eyes.right, "up", "down"),
        _ => ("Side to side", eyes.closer, "apart", "closer"),
    };
    let mut words = String::<24>::new();
    let way = if value == 0 { "" } else if value < 0 { less } else { more };
    let _ = write!(words, "{name}: {} {way}", value.unsigned_abs());
    painter.draw_text(words.trim_end(), cx, 44.0, 22, PEAK, 255, TextAlign::Center);
    // Each press goes on to the next value, and the last one saves.
    painter.draw_text(if at == FIT_LAST { "Press to save" } else { "Turn until you see one cross, then press" }, cx, 182.0, 16, TEXT, 255, TextAlign::Center);
}

impl IoLocalApp for SettingsApp {
    #[inline]
    fn id(&self) -> AppId {
        AppId::Settings
    }

    #[inline]
    fn capabilities(&self) -> AppCapabilities {
        AppCapabilities {
            imu_pointer: false,
            uses_imu_spatial: true,
            // While Roll Back's choices are open the app is looked in on, so that they close
            // by themselves on time.
            continuous_render: self.easing() || self.rollback_armed,
            // A nod is a pitch of the head, and pitch moves the rows here: it confirms nothing.
            allow_nod_confirm: false,
        }
    }

    /// Roll Back's answer cannot be taken back, the extra memory is started by its switch, and the
    /// last press of "Eye fit" saves.
    /// Of the rest the shell keeps what a setting was.
    fn press_stays(&self, _sys: &SystemSnapshot) -> bool {
        self.rollback_armed || self.fitting == Some(FIT_LAST) || self.selected_row() == SettingRow::ExtraMemory
    }

    fn undo_press(&mut self) {
        (self.editing, self.rollback_armed, self.rollback_chosen, self.about_show_ble, self.fitting) = self.before;
        self.rollback_idle_s = 0.0;
    }

    fn on_enter(&mut self, sys: &SystemSnapshot) {
        self.sync_snapshot(sys);
        // The row last chosen is kept; where the head is now is its middle.
        let at = self.tilt.selected();
        self.tilt.open(SETTINGS_COUNT as u8, at);
        self.caret = at as f32;
        self.scroll = self.first_in_view() as f32;
        self.mark.snap(at as f32);
        self.fitting = None;
        self.editing = false;
        self.cancel_rollback();
    }

    fn on_exit(&mut self) {
        self.fitting = None;
        self.editing = false;
        self.cancel_rollback();
    }

    fn on_input(
        &mut self,
        input: AppInput,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        self.sync_snapshot(sys);
        match input {
            AppInput::CrownRotate(steps) if steps != 0 => {
                if let Some(at) = self.fitting {
                    let mut eyes = sys.eyes;
                    let value = match at {
                        0 => &mut eyes.left,
                        1 => &mut eyes.right,
                        _ => &mut eyes.closer,
                    };
                    let most = EyeFit::MOST as i16;
                    *value = (*value as i16 + steps.clamp(-2 * most, 2 * most)).clamp(-most, most) as i8;
                    if eyes != sys.eyes {
                        let _ = cmds.push(ShellCmd::UpdateSetting(SettingDelta::SetEyes(eyes)));
                    }
                } else if self.rollback_armed {
                    // Down or right is "Roll back", up or left is Cancel; neither does anything yet.
                    self.rollback_chosen = steps > 0;
                    self.rollback_idle_s = 0.0;
                } else if self.editing {
                    self.adjust(self.selected_row(), steps, sys, cmds);
                } else {
                    let moved = self.tilt.step(i32::from(steps));
                    self.chose(moved);
                }
            }
            AppInput::CrownPress | AppInput::TempleTap => self.press(cmds),
            AppInput::ImuMotion { pitch_deg, pitch_rate_dps, .. } => {
                if self.editing || self.rollback_armed || self.fitting.is_some() || sys.hold_still {
                    self.tilt.let_go();
                    return;
                }
                // The sensor's pitch grows upward; the rows run downward.
                let moved = self.tilt.motion(-pitch_deg, -pitch_rate_dps, pitch_rate_dps);
                self.chose(moved);
                if libm::fabsf(self.tilt.position() - self.caret) < 0.08 {
                    self.caret = self.tilt.position();
                }
            }
            _ => {}
        }
    }

    fn tick(
        &mut self,
        dt_s: f32,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _cmds: &mut ShellCmdQueue,
    ) {
        self.sync_snapshot(sys);
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        if self.rollback_armed {
            self.rollback_idle_s += dt_s;
            if self.rollback_idle_s >= ROLLBACK_IDLE_S {
                self.cancel_rollback();
            }
        }
        self.policy = sys.motion;
        self.part_ms += dt_s.min(3600.0) * 1000.0;
        let whole = self.part_ms as u32;
        self.part_ms -= whole as f32;
        self.now += whole as Ms;
        let moved = self.tilt.tick(dt_s);
        self.chose(moved);
        // The brackets go to the row chosen, if they are not on their way there already.
        let chosen = self.tilt.selected() as f32;
        if self.mark.target() != chosen {
            self.mark.set(self.now, chosen, self.policy);
        }
        let k = if self.policy == MotionPolicy::Reduced { 1.0 } else { part(dt_s, EASE_TAU_S) };
        let (caret, scroll) = (self.tilt.position(), self.first_in_view() as f32);
        self.caret += (caret - self.caret) * k;
        self.scroll += (scroll - self.scroll) * k;
        if !self.easing() {
            self.caret = caret;
            self.scroll = scroll;
        }
    }

    fn state_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u8(AppId::Settings.as_u8());
        hasher.write_u8(self.tilt.selected());
        hasher.write_f32_quantized(self.caret, 0.01);
        hasher.write_f32_quantized(self.scroll, 0.01);
        hasher.write_f32_quantized(self.mark.value(self.now), 0.01);
        hasher.write_bool(self.editing);
        hasher.write_u8(self.fitting.map_or(u8::MAX, |at| at));
        hasher.write_bool(self.rollback_armed);
        hasher.write_bool(self.rollback_chosen);
        hasher.write_bool(self.about_show_ble);
        hasher.write_bool(self.tilt.walking());
        if let Some(shown) = self.shown {
            hasher.write_u32(u32::from_le_bytes(shown.eyes.to_bytes()));
            hasher.write_u8(shown.wake_mode.to_u8());
            hasher.write_u8(shown.distance_preset);
            hasher.write_u8(shown.brightness);
            hasher.write_u8(shown.parallax_pct);
            hasher.write_u8(shown.tap_sensitivity);
            hasher.write_bool(shown.light_home);
            hasher.write_bool(shown.look_around);
            hasher.write_bool(shown.dwell_open);
            hasher.write_bool(shown.motion_full);
            hasher.write_bool(shown.factory_depth);
            hasher.write_u8(shown.crown_level);
            hasher.write_bool(shown.extra_memory);
            hasher.write_u8(shown.extra_memory_note);
            hasher.write_u8(shown.dashboard);
            hasher.write_u8(shown.dashboards);
            hasher.write_u32(shown.dashboard_name);
            hasher.write_bool(shown.debug_hud);
            hasher.write_bool(shown.ble_connected);
            hasher.write_bool(shown.font_ready);
            // The heading is on show only in the line under the About row.
            if self.selected_row() == SettingRow::AboutSystem {
                hasher.write_bool(shown.compass_set_up);
                hasher.write_u32(shown.compass_deg.map_or(u32::MAX, u32::from));
            }
            hasher.write_u8(shown.battery_left_pct);
            hasher.write_u8(shown.battery_right_pct);
        }
    }

    fn render<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _hits: &mut HitTable<32>,
    ) {
        self.sync_snapshot(sys);
        if let Some(at) = self.fitting {
            return render_fit(painter, at, sys.eyes);
        }
        let sel = self.selected_index();
        let first = self.first_in_view();
        let last_y = ROW_Y + (ROWS_IN_VIEW as f32 - 1.0) * ROW_PITCH;

        // The rail: a stop for each row in view, longer at an end that has more rows past it.
        let top = if first > 0 { 8.0 } else { ROW_Y - 6.0 };
        let bottom = if first + ROWS_IN_VIEW < SETTINGS_COUNT { last_y + 22.0 } else { last_y + 12.0 };
        painter.stroke_line(RAIL_X, top, RAIL_X, bottom, 2.0, true, TRACE, 255);
        for slot in 0..ROWS_IN_VIEW {
            draw_rail_stop(painter, RAIL_X, ROW_Y + slot as f32 * ROW_PITCH, first + slot == sel, PEAK, QUIET);
        }
        let head = (ROW_Y + (self.caret - self.scroll) * ROW_PITCH).clamp(ROW_Y - 6.0, last_y + 12.0);
        painter.fill_poly(&[(26.0, head - 7.0), (26.0, head + 7.0), (36.0, head)], PEAK, 255);

        // The rows, which slide under a window when the list moves.
        painter.with_clip(RectF::new(0.0, 4.0, VIEWPORT_W, last_y + 22.0), |p| {
            for row in SettingRow::ALL {
                let y = ROW_Y + (row.index() as f32 - self.scroll) * ROW_PITCH;
                if !(-ROW_PITCH..=last_y + ROW_PITCH).contains(&y) {
                    continue;
                }
                let on = row.index() == sel;
                let open = on && self.editing;
                let tone = if on { PEAK } else { QUIET };
                let px = if on { 22 } else { 19 };
                draw_menu_icon(p, row.icon(), ICON_X, y, if on { 30.0 } else { 24.0 }, if on { 2.6 } else { 2.0 }, tone, 255);
                p.draw_text(row.label(), LABEL_X, y + 2.0, px, if open { TEXT } else { tone }, 255, TextAlign::Left);

                let mut value = String::<24>::new();
                self.value(row, sys, &mut value);
                let chevrons = on && row.kind() == RowKind::Value;
                let value_right = if chevrons {
                    RIGHT - 22.0
                } else if on {
                    RIGHT - 6.0
                } else {
                    RIGHT
                };
                p.draw_text(value.as_str(), value_right, y + 2.0, px, tone, 255, TextAlign::Right);
                let (value_w, _) = p.measure_text(value.as_str(), px);
                let value_left = value_right - value_w;
                if chevrons {
                    draw_menu_icon(p, MenuIcon::ChevronRight, RIGHT - 4.0, y, 16.0, 2.0, PEAK, 255);
                    draw_menu_icon(p, MenuIcon::ChevronLeft, value_left - 12.0, y, 16.0, 2.0, PEAK, 255);
                }
                if let Some(full) = row.meter(sys) {
                    // The meter ends clear of the value (and of its chevron when chosen).
                    let x1 = if on { value_left - 32.0 } else { (value_left - 10.0).min(440.0) };
                    let x0 = x1 - 80.0;
                    p.stroke_line(x0, y, x1, y, 2.0, true, TRACE, 255);
                    let full = full.clamp(0.0, 1.0);
                    if full > 0.02 {
                        p.stroke_line(x0, y, x0 + 80.0 * full, y, 3.0, true, if on { TEXT } else { QUIET }, 255);
                    }
                }
                if open {
                    // Open: the brackets close in on the value the crown now turns.
                    draw_round_brackets(p, value_left - 28.0, y - 17.0, RIGHT + 12.0, y + 17.0, 10.0, 5.0, 2.0, PEAK, 255);
                } else if on {
                    // The brackets, where they have glided to down the list.
                    let y = ROW_Y + (self.mark.value(self.now) - self.scroll) * ROW_PITCH;
                    draw_round_brackets(p, 66.0, y - 21.0, RIGHT + 12.0, y + 21.0, 12.0, 5.0, 2.0, PEAK, 255);
                }
            }
        });

        // One line of words, and where in the list this is.
        let mut about = String::<80>::new();
        let row = self.selected_row();
        let hint = if self.editing {
            "Turn: adjust  \u{b7}  press: done"
        } else if self.is_rollback_chosen() {
            "Press: go back to the stock firmware"
        } else if self.rollback_armed {
            "Turn: choose  \u{b7}  press: cancel"
        } else if self.tilt.walking() {
            "Walking  \u{b7}  turn the crown to move"
        } else if row == SettingRow::AboutSystem {
            Self::format_about_summary(sys, &mut about);
            about.as_str()
        } else if row == SettingRow::FactoryDepth {
            "On: distances as measured for this pair"
        } else if row == SettingRow::ExtraMemory {
            "64 MB for apps, about 2 mA"
        } else if row == SettingRow::EyeFit {
            "If you see two pictures, or one is cut off"
        } else if row == SettingRow::CrownFeel {
            "How far to turn for one step"
        } else if row.kind() == RowKind::Value {
            "Press: adjust  \u{b7}  press twice: back"
        } else {
            "Press: change  \u{b7}  press twice: back"
        };
        painter.draw_text(hint, LABEL_X, FOOT_Y, 16, TEXT, 255, TextAlign::Left);
        let mut place = String::<12>::new();
        let _ = write!(place, "{} of {}", sel + 1, SETTINGS_COUNT);
        painter.draw_text(place.as_str(), RIGHT, FOOT_Y, 16, TEXT, 255, TextAlign::Right);
    }
}

#[cfg(test)]
mod tests;
