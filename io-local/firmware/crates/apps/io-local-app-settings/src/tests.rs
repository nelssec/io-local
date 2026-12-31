//! The settings list: that every tile of the grid it replaces has a row that still does what
//! the tile did, how the head and the crown move through it, and what is drawn.

use super::*;
use io_local_icons::Icon;
use io_local_ui::Tilt25D;

const DT: f32 = 1.0 / 60.0;

#[derive(Debug, Clone, PartialEq)]
enum Cmd {
    Stroke { w: f32 },
    Arc { cx: f32, cy: f32, r: f32, luma: u8 },
    Line { x0: f32, y0: f32, x1: f32, y1: f32, w: f32, luma: u8 },
    Poly { pts: Vec<(f32, f32)> },
    Text { text: std::string::String, x: f32, y: f32, px: u8, luma: u8 },
    Forbidden(&'static str),
}

#[derive(Default)]
struct Recorder {
    cmds: Vec<Cmd>,
}

impl Recorder {
    fn text(&self, needle: &str) -> Option<(f32, f32, u8, u8)> {
        self.cmds.iter().find_map(|cmd| match cmd {
            Cmd::Text { text, x, y, px, luma } if text == needle => Some((*x, *y, *px, *luma)),
            _ => None,
        })
    }

    fn texts(&self) -> Vec<&str> {
        self.cmds
            .iter()
            .filter_map(|cmd| match cmd {
                Cmd::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The corners of the brackets: quarter arcs of radius 5 at peak brightness.
    fn bracket_box(&self) -> Option<(f32, f32, f32, f32)> {
        let corners: Vec<(f32, f32)> = self
            .cmds
            .iter()
            .filter_map(|cmd| match cmd {
                Cmd::Arc { cx, cy, r, luma: 255 } if *r == 5.0 => Some((*cx, *cy)),
                _ => None,
            })
            .collect();
        if corners.len() != 4 {
            return None;
        }
        let min = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::INFINITY, f32::min);
        let max = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::NEG_INFINITY, f32::max);
        Some((min(|c| c.0) - 5.0, min(|c| c.1) - 5.0, max(|c| c.0) + 5.0, max(|c| c.1) + 5.0))
    }

    fn caret_y(&self) -> Option<f32> {
        self.cmds.iter().find_map(|cmd| match cmd {
            Cmd::Poly { pts } if pts.len() == 3 => Some(pts[2].1),
            _ => None,
        })
    }
}

impl RenderBackend for Recorder {
    fn clear(&mut self, _luma: u8) {}
    fn set_eye(&mut self, _eye_sign: f32, _parallax_scale: f32) {}
    fn set_depth(&mut self, _depth_px: f32) {}
    fn set_clip(&mut self, _clip: Option<RectF>) {}
    fn set_tilt(&mut self, _tilt: Tilt25D) {}
    fn fill_rect(&mut self, _r: RectF, _radius: f32, _luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Forbidden("filled box"));
    }
    fn stroke_rect(&mut self, _r: RectF, _radius: f32, _stroke_w: f32, _luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Forbidden("box"));
    }
    fn fill_linear_grad_rect(
        &mut self,
        _r: RectF,
        _radius: f32,
        _p0: (f32, f32),
        _p1: (f32, f32),
        _l0: u8,
        _l1: u8,
        _a0: u8,
        _a1: u8,
    ) {
        self.cmds.push(Cmd::Forbidden("filled box"));
    }
    fn fill_circle(&mut self, _cx: f32, _cy: f32, _r: f32, _luma: u8, _alpha: u8) {}
    fn stroke_circle(&mut self, _cx: f32, _cy: f32, _r: f32, w: f32, _luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Stroke { w });
    }
    fn stroke_arc(&mut self, cx: f32, cy: f32, r: f32, _start: f32, _sweep: f32, w: f32, luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Stroke { w });
        self.cmds.push(Cmd::Arc { cx, cy, r, luma });
    }
    fn stroke_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, _round: bool, luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Stroke { w });
        self.cmds.push(Cmd::Line { x0, y0, x1, y1, w, luma });
    }
    fn fill_poly(&mut self, pts: &[(f32, f32)], _luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Poly { pts: pts.to_vec() });
    }
    fn stroke_polyline(&mut self, _pts: &[(f32, f32)], w: f32, _closed: bool, _luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Stroke { w });
    }
    fn draw_icon(&mut self, _icon: Icon, _cx: f32, _cy: f32, _size: f32, _rot: f32, _luma: u8, _alpha: u8) {
        self.cmds.push(Cmd::Forbidden("bitmap icon"));
    }
    fn draw_text(&mut self, text: &str, x: f32, y: f32, px: u8, luma: u8, _alpha: u8, _align: TextAlign) {
        self.cmds.push(Cmd::Text { text: text.into(), x, y, px, luma });
    }
    fn draw_text_sweep(
        &mut self,
        _t: &str,
        _x: f32,
        _y: f32,
        _px: u8,
        _p: f32,
        _f: f32,
        _b: u8,
        _d: u8,
        _a: u8,
        _al: TextAlign,
    ) {
    }
    fn measure_text(&self, text: &str, px: u8) -> (f32, f32) {
        (text.chars().count() as f32 * px as f32 * 0.5, px as f32)
    }
    fn apply_radial_dim(&mut self, _cx: f32, _cy: f32, _r: f32, _f: f32, _a: u8) {}
    fn apply_edge_fade(&mut self, _l: f32, _r: f32, _t: f32, _b: f32) {}
}

struct Rig {
    app: SettingsApp,
    sys: SystemSnapshot,
    anim: DefaultAnimBank,
    cmds: ShellCmdQueue,
    /// The head's pitch as the sensor gives it: growing UPWARD.
    pitch: f32,
}

impl Rig {
    fn new() -> Self {
        let mut rig = Self {
            app: SettingsApp::new(),
            sys: SystemSnapshot::default(),
            anim: DefaultAnimBank::new(),
            cmds: ShellCmdQueue::new(),
            pitch: -5.0,
        };
        rig.app.on_enter(&rig.sys);
        rig.read(0.0);
        rig
    }

    fn on(row: SettingRow) -> Self {
        let mut rig = Self::new();
        rig.app.select_row(row);
        rig.rest(0.5);
        rig
    }

    fn input(&mut self, input: AppInput) {
        self.app.on_input(input, &self.sys, &mut self.anim, &mut self.cmds);
    }

    fn read(&mut self, down_dps: f32) {
        self.input(AppInput::ImuMotion {
            yaw_deg: 0.0,
            pitch_deg: self.pitch,
            roll_deg: 0.0,
            yaw_rate_dps: 0.0,
            pitch_rate_dps: -down_dps,
            dt_s: DT,
        });
    }

    fn tick(&mut self) {
        self.app.tick(DT, &self.sys, &mut self.anim, &mut self.cmds);
    }

    /// Pitch the head `deg` DOWN (up if negative) at `dps`.
    fn nod(&mut self, deg: f32, dps: f32) {
        let frames = (deg.abs() / dps / DT).ceil().max(1.0) as usize;
        for _ in 0..frames {
            self.pitch -= deg / frames as f32;
            self.read(dps * deg.signum());
            self.tick();
        }
    }

    fn rest(&mut self, s: f32) {
        for _ in 0..(s / DT).round() as usize {
            self.tick();
        }
    }

    /// Two steps a second: three degrees up and down.
    fn walk(&mut self, frames: core::ops::Range<usize>, mut each: impl FnMut(&Self)) {
        for i in frames {
            let w = core::f32::consts::TAU * 2.0;
            let t = i as f32 * DT;
            self.input(AppInput::ImuMotion {
                yaw_deg: 0.0,
                pitch_deg: -5.0 + 3.0 * libm::sinf(w * t),
                roll_deg: 0.0,
                yaw_rate_dps: 0.0,
                pitch_rate_dps: 3.0 * w * libm::cosf(w * t),
                dt_s: DT,
            });
            self.tick();
            each(self);
        }
    }

    /// The one setting asked for, taken off the queue.
    fn asked(&mut self) -> Option<SettingDelta> {
        let found = self.cmds.iter().find_map(|cmd| match cmd {
            ShellCmd::UpdateSetting(delta) => Some(*delta),
            _ => None,
        });
        assert!(self.cmds.len() <= 1, "one thing at a time: {:?}", self.cmds);
        self.cmds.clear();
        found
    }

    fn draw(&mut self) -> Recorder {
        let mut backend = Recorder::default();
        let mut hits = HitTable::<32>::new();
        let mut painter = StereoPainter::new(&mut backend);
        self.app.render(&mut painter, &self.sys, &mut self.anim, &mut hits);
        backend
    }

    fn hash(&self) -> u64 {
        let mut hasher = StateHasher::new();
        self.app.state_hash(&mut hasher);
        hasher.finish()
    }
}

// ---------------------------------------------------------------------------------------
// Nothing the grid did is lost
// ---------------------------------------------------------------------------------------

/// The ten tiles of the 5 x 2 grid this list replaces, by the labels they had.
const FORMER_TILES: [&str; 10] = [
    "Auto Wake",
    "Focus",
    "Brightness",
    "Parallax",
    "Quiet Home",
    "Sensitivity",
    "Look Around",
    "Debug HUD",
    "About",
    "Roll Back",
];

#[test]
fn every_former_tile_has_a_row_and_there_are_three_new_ones() {
    let labels: Vec<&str> = SettingRow::ALL.iter().map(|row| row.label()).collect();
    for tile in FORMER_TILES {
        assert!(labels.contains(&tile), "no row for the old tile {tile:?}");
    }
    let new: Vec<&&str> = labels.iter().filter(|label| !FORMER_TILES.contains(label)).collect();
    assert_eq!(new, [&"Hold to open", &"Motion", &"Factory depth", &"Crown", &"Extra memory", &"Dashboard", &"Eye fit"]);
    assert_eq!(labels.len(), SETTINGS_COUNT);
    // The first four are those of the approved mock-up, in its order.
    assert_eq!(labels[..4], ["Brightness", "Focus", "Look Around", "Sensitivity"]);
}

/// Was `widget_id_roundtrip_for_all_rows` (there are no pointer targets any more).
#[test]
fn rows_and_their_indices_agree() {
    for (index, row) in SettingRow::ALL.iter().enumerate() {
        assert_eq!(row.index(), index);
        assert_eq!(SettingRow::from_index(index), Some(*row));
    }
    assert_eq!(SettingRow::from_index(SETTINGS_COUNT), None);
}

#[test]
fn a_press_flips_each_switch() {
    for (row, delta) in [
        (SettingRow::LookAround, SettingDelta::ToggleLookAround),
        (SettingRow::HoldToOpen, SettingDelta::ToggleDwellOpen),
        (SettingRow::LightHome, SettingDelta::ToggleLightHome),
        (SettingRow::DebugHud, SettingDelta::ToggleDebugHud),
        (SettingRow::Motion, SettingDelta::ToggleMotion),
        (SettingRow::FactoryDepth, SettingDelta::ToggleFactoryDepth),
        (SettingRow::ExtraMemory, SettingDelta::ToggleExtraMemory),
    ] {
        assert_eq!(row.kind(), RowKind::Switch);
        for input in [AppInput::CrownPress, AppInput::TempleTap] {
            let mut rig = Rig::on(row);
            rig.input(input);
            assert_eq!(rig.asked(), Some(delta), "{row:?}");
            assert!(!rig.app.is_editing());
        }
    }
}

/// Off as it comes, and its hint says what it does.
#[test]
fn factory_depth_comes_off_and_says_what_it_is() {
    let mut rig = Rig::on(SettingRow::FactoryDepth);
    assert!(!rig.sys.factory_depth);
    let off = (rig.draw(), rig.hash());
    assert!(off.0.text("Off").is_some());
    assert!(off.0.text("On: distances as measured for this pair").is_some());
    rig.sys.factory_depth = true;
    rig.tick();
    assert!(rig.draw().text("On").is_some());
    assert_ne!(rig.hash(), off.1, "drawn again when it changes");
}

#[test]
fn the_extra_memory_row_says_when_there_is_none() {
    let mut rig = Rig::on(SettingRow::ExtraMemory);
    for (on, note, said) in [(true, 1, "On"), (true, 2, "On"), (true, 28, "Not available"), (false, 28, "Off"), (false, 3, "Off")] {
        (rig.sys.extra_memory, rig.sys.extra_memory_note) = (on, note);
        rig.tick();
        assert!(rig.draw().text(said).is_some(), "{on} {note}");
    }
    assert!(rig.draw().text("64 MB for apps, about 2 mA").is_some());
}

/// Medium as it comes; opened with a press, the crown sets Light or Firm and stops at the ends.
#[test]
fn the_crown_row_sets_how_far_a_step_is() {
    let mut rig = Rig::on(SettingRow::CrownFeel);
    let before = (rig.draw(), rig.hash());
    assert!(before.0.text("Medium").is_some());
    rig.input(AppInput::CrownPress);
    assert!(rig.app.is_editing());
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetCrownLevel(2)));
    rig.sys.crown_level = 2;
    rig.tick();
    assert!(rig.draw().text("Firm").is_some());
    assert_ne!(rig.hash(), before.1);
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.asked(), None, "already at the end");
    rig.input(AppInput::CrownRotate(-5));
    assert_eq!(rig.asked(), Some(SettingDelta::SetCrownLevel(0)));
}

#[test]
fn the_dashboard_row_goes_through_the_built_in_one_and_those_there_are() {
    let mut rig = Rig::on(SettingRow::Dashboard);
    assert!(rig.draw().text("Built in").is_some());
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.asked(), None, "none is stored");
    rig.sys.dashboards = 0b1000_0010;
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetDashboard(2)));
    rig.sys.dashboard = 2;
    rig.tick();
    let before = rig.hash();
    rig.sys.dashboard_name = "Focus + list".try_into().unwrap();
    rig.tick();
    assert_ne!(rig.hash(), before, "its name has come");
    assert!(rig.draw().text("Focus + list").is_some());
    rig.input(AppInput::CrownRotate(3));
    assert_eq!(rig.asked(), Some(SettingDelta::SetDashboard(8)), "the last there is");
    rig.input(AppInput::CrownRotate(-1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetDashboard(0)));
}

/// Was `crown_rotate_adjusts_hovered_brightness_and_parallax`: the value is opened with a
/// press where it used to be pointed at.
#[test]
fn an_open_value_is_changed_by_the_crown_brightness_and_parallax() {
    let mut rig = Rig::on(SettingRow::Brightness);
    rig.input(AppInput::CrownPress);
    assert!(rig.app.is_editing());
    assert_eq!(rig.asked(), None, "opening changes nothing yet");
    assert!(rig.draw().text("Auto").is_some() && rig.draw().text("Turn: adjust  \u{b7}  press: done").is_some());
    rig.input(AppInput::CrownRotate(2));
    assert_eq!(rig.asked(), None, "Auto is the end of it");
    rig.input(AppInput::CrownRotate(-2));
    assert_eq!(rig.asked(), Some(SettingDelta::SetBrightness(180)));
    assert_eq!(rig.app.selected_row(), SettingRow::Brightness, "the crown no longer moves rows");
    rig.sys.brightness = 250;
    rig.input(AppInput::CrownRotate(3));
    assert_eq!(rig.asked(), Some(SettingDelta::SetBrightness(255)));
    rig.sys.brightness = 255;
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetBrightness(io_local_app_sdk::BRIGHTNESS_AUTO)), "past the brightest");
    // A second press closes it, and the crown moves rows again.
    rig.input(AppInput::CrownPress);
    assert!(!rig.app.is_editing());
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.app.selected_row(), SettingRow::DistancePreset);
    assert_eq!(rig.asked(), None);

    let mut rig = Rig::on(SettingRow::Parallax);
    rig.input(AppInput::TempleTap);
    rig.input(AppInput::CrownRotate(-3));
    assert_eq!(rig.asked(), Some(SettingDelta::SetParallaxPct(70)));
}

/// Was `crown_rotate_adjusts_discrete_and_toggle_settings`. The switches it turned with the
/// crown are flipped with a press now (`a_press_flips_each_switch`).
#[test]
fn an_open_value_is_changed_by_the_crown_focus_sensitivity_and_wake() {
    let mut rig = Rig::on(SettingRow::DistancePreset);
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetDistancePreset(2)));

    let mut rig = Rig::on(SettingRow::TapSensitivity);
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(-1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetTapSensitivity(0)));

    let mut rig = Rig::on(SettingRow::WakeMode);
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(-1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetWakeMode(WakeMode::Off)));
    rig.sys.wake_mode = WakeMode::Off;
    rig.input(AppInput::CrownRotate(-1));
    assert_eq!(rig.asked(), Some(SettingDelta::SetWakeMode(WakeMode::HeadDown)));

    // Turning the crown on Roll Back only moves on: it never arms or asks for it.
    let mut rig = Rig::on(SettingRow::StockRollback);
    rig.input(AppInput::CrownRotate(1));
    rig.input(AppInput::CrownRotate(-1));
    assert_eq!(rig.asked(), None);
    assert!(!rig.app.is_rollback_armed());
}

/// Was `rollback_requires_double_click`, then two presses.
#[test]
fn roll_back_is_done_only_by_choosing_it_and_pressing_again() {
    let mut rig = Rig::on(SettingRow::StockRollback);
    // A press opens two choices, with Cancel the one chosen: a second press does nothing.
    rig.input(AppInput::CrownPress);
    assert!(rig.app.is_rollback_armed() && !rig.app.is_rollback_chosen());
    assert_eq!(rig.asked(), None);
    assert!(rig.draw().text("[Cancel]  Roll back").is_some());
    rig.input(AppInput::CrownPress);
    assert!(!rig.app.is_rollback_armed());
    assert_eq!(rig.asked(), None, "two presses in a row cancel");
    // So do any number of them.
    for _ in 0..6 {
        rig.input(AppInput::CrownPress);
        assert_eq!(rig.asked(), None);
    }
    assert!(!rig.app.is_rollback_armed());

    // Turning to "Roll back" asks for nothing either; turning back is Cancel again.
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(1));
    assert!(rig.app.is_rollback_chosen());
    assert_eq!(rig.app.selected_row(), SettingRow::StockRollback, "the crown moves the choice, not the row");
    assert!(rig.draw().text("Cancel  [Roll back]").is_some());
    assert_eq!(rig.asked(), None);
    rig.input(AppInput::CrownRotate(-1));
    assert!(rig.app.is_rollback_armed() && !rig.app.is_rollback_chosen());
    rig.input(AppInput::CrownPress);
    assert_eq!(rig.asked(), None);

    // Open, choose it, press: only that does it, once.
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(1));
    rig.input(AppInput::CrownPress);
    assert_eq!(rig.asked(), Some(SettingDelta::RequestStockRollback));
    assert!(!rig.app.is_rollback_armed());
    rig.input(AppInput::CrownPress);
    assert_eq!(rig.asked(), None, "the next press only opens the choices again");
    assert!(rig.app.is_rollback_armed() && !rig.app.is_rollback_chosen());
    rig.input(AppInput::CrownPress);
}

#[test]
fn roll_back_chosen_and_left_alone_or_left_behind_is_cancelled() {
    // Eight seconds with nothing done: the choices close, and a press then only opens them.
    let mut rig = Rig::on(SettingRow::StockRollback);
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(1));
    assert!(rig.app.capabilities().continuous_render, "the app is looked in on while they are open");
    rig.rest(ROLLBACK_IDLE_S - 0.5);
    assert!(rig.app.is_rollback_chosen());
    rig.rest(1.0);
    assert!(!rig.app.is_rollback_armed());
    rig.input(AppInput::CrownPress);
    assert_eq!(rig.asked(), None);
    assert!(rig.app.is_rollback_armed() && !rig.app.is_rollback_chosen());
    // Turning the crown starts the eight seconds again.
    rig.rest(ROLLBACK_IDLE_S - 1.0);
    rig.input(AppInput::CrownRotate(1));
    rig.rest(ROLLBACK_IDLE_S - 1.0);
    assert!(rig.app.is_rollback_chosen());

    // The head does not move the rows while they are open, and so cannot be what chooses.
    rig.nod(-12.0, 10.0);
    assert_eq!(rig.app.selected_row(), SettingRow::StockRollback);
    assert_eq!(rig.asked(), None);

    // Leaving the app, or coming into it, closes them.
    rig.app.on_exit();
    assert!(!rig.app.is_rollback_armed());
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownRotate(1));
    rig.app.on_enter(&rig.sys);
    assert!(!rig.app.is_rollback_armed());
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownPress);
    assert_eq!(rig.asked(), None);
}

#[test]
fn about_shows_batteries_then_the_link_and_its_summary_below() {
    let mut rig = Rig::on(SettingRow::AboutSystem);
    rig.sys.battery_left_pct = 82;
    rig.sys.battery_right_pct = 80;
    let frame = rig.draw();
    assert!(frame.text("L82 R80").is_some());
    assert!(frame.text("OS 0.5 - ASCII - BLE standby - Compass: not set up").is_some());
    rig.input(AppInput::CrownPress);
    assert!(rig.app.about_shows_ble());
    assert!(rig.draw().text("Offline").is_some());
    assert_eq!(rig.asked(), None);
}

#[test]
fn about_says_how_the_compass_stands_and_follows_the_heading_only_while_it_is_chosen() {
    let mut rig = Rig::on(SettingRow::AboutSystem);
    rig.sys.compass_set_up = true;
    // Set up, and not being read just now (or no reading in the last seconds).
    assert!(rig.draw().text("OS 0.5 - ASCII - BLE standby - Compass: set up").is_some());
    rig.sys.compass_deg = Some(46);
    assert!(rig.draw().text("OS 0.5 - ASCII - BLE standby - Compass: set up, 46\u{b0}").is_some());
    rig.sys.compass_true = true;
    rig.sys.ble_connected = true;
    rig.sys.font_ready = true;
    assert!(rig.draw().text("OS 0.5 - CJK font - BLE linked - Compass: set up, 46\u{b0} true").is_some());
    // The longest it can be fits.
    rig.sys.ble_connected = false;
    rig.sys.compass_deg = Some(359);
    let mut longest = heapless::String::<80>::new();
    SettingsApp::format_about_summary(&rig.sys, &mut longest);
    assert_eq!(longest.as_str(), "OS 0.5 - CJK font - BLE standby - Compass: set up, 359\u{b0} true");
}

// ---------------------------------------------------------------------------------------
// The head and the crown
// ---------------------------------------------------------------------------------------

/// Was `capabilities_enable_imu_pointer_matching_quick_panel`: the pointer is gone, the head's
/// pitch is followed in its place, and a nod confirms nothing.
#[test]
fn the_list_follows_the_head_without_a_pointer_or_a_nod() {
    let mut rig = Rig::new();
    let caps = rig.app.capabilities();
    assert!(!caps.imu_pointer);
    assert!(caps.uses_imu_spatial);
    assert!(!caps.continuous_render);
    assert!(!caps.allow_nod_confirm);
    rig.input(AppInput::NodConfirm);
    assert_eq!(rig.asked(), None);
    assert!(!rig.app.is_editing());
}

#[test]
fn pitching_down_moves_down_the_rows_four_degrees_a_row_with_hysteresis() {
    let mut rig = Rig::new();
    assert_eq!(rig.app.selected_row(), SettingRow::Brightness);
    rig.nod(0.9, 5.0);
    assert_eq!(rig.app.tilt().position(), 0.0, "inside the dead zone");
    rig.nod(1.4, 5.0); // 2.3 degrees: 57 %
    assert_eq!(rig.app.selected_index(), 0);
    rig.nod(0.2, 5.0); // 2.5 degrees: 62 %
    assert_eq!(rig.app.selected_index(), 1);
    rig.nod(-0.8, 5.0); // back to 1.7: 42 %, still the second row
    assert_eq!(rig.app.selected_index(), 1);
    rig.nod(-0.2, 5.0); // 1.5: 37 %
    assert_eq!(rig.app.selected_index(), 0);
    // Two rows down is eight degrees.
    rig.nod(6.5, 15.0);
    assert_eq!(rig.app.selected_index(), 2);
    assert_eq!(rig.asked(), None, "the head changes no setting");
}

/// Eleven rows are forty degrees: the head reaches two rows from where it last rested.
#[test]
fn the_head_reaches_two_rows_from_where_it_rested() {
    let mut rig = Rig::new();
    rig.nod(25.0, 30.0);
    assert_eq!(rig.app.selected_index(), 2);
    rig.rest(0.8);
    rig.nod(25.0, 30.0);
    assert_eq!(rig.app.selected_index(), 4);
    rig.nod(-2.5, 10.0); // turning back answers at once
    assert_eq!(rig.app.selected_index(), 3);
}

#[test]
fn crown_steps_move_the_rows_and_make_the_head_the_middle_of_the_new_one() {
    let mut rig = Rig::new();
    rig.nod(2.0, 5.0); // half way to the second row
    rig.input(AppInput::CrownRotate(2));
    assert_eq!(rig.app.selected_row(), SettingRow::LookAround);
    assert_eq!(rig.app.tilt().position(), 2.0);
    rig.nod(2.0, 5.0);
    assert_eq!(rig.app.selected_row(), SettingRow::LookAround, "a whole 60 % again from here");
    rig.input(AppInput::CrownRotate(-9));
    assert_eq!(rig.app.selected_index(), 0, "the list has ends");
    rig.input(AppInput::CrownRotate(40));
    assert_eq!(rig.app.selected_index(), SETTINGS_COUNT - 1);
}

#[test]
fn nothing_changes_or_opens_by_resting_on_a_row() {
    let mut rig = Rig::new();
    rig.sys.dwell_open = true; // "Hold to open" is for the app menu only
    rig.nod(8.0, 10.0);
    rig.rest(10.0);
    assert_eq!(rig.asked(), None);
    assert!(!rig.app.is_editing());
    assert_eq!(rig.app.selected_row(), SettingRow::LookAround);
}

#[test]
fn while_a_value_is_open_the_head_moves_nothing_and_starts_afresh_after() {
    let mut rig = Rig::on(SettingRow::DistancePreset);
    rig.input(AppInput::CrownPress);
    rig.nod(12.0, 15.0);
    assert_eq!(rig.app.selected_row(), SettingRow::DistancePreset);
    assert!(rig.app.is_editing());
    rig.input(AppInput::CrownPress);
    rig.read(0.0);
    assert_eq!(rig.app.selected_row(), SettingRow::DistancePreset, "no jump for the head having moved");
    rig.nod(2.6, 5.0);
    assert_eq!(rig.app.selected_row(), SettingRow::LookAround);
}

/// Looking up to wake the display and the nod that confirms a banner are both pitch. Neither
/// runs through the list: a look up from the top row leaves it on the top row and takes the
/// list with it, and a quick nod (over 60 degrees a second) is not followed.
#[test]
fn a_look_up_or_a_quick_nod_does_not_run_through_the_list() {
    let mut rig = Rig::new();
    rig.nod(-19.0, 30.0); // the wake gesture's angle, upward
    assert_eq!(rig.app.selected_index(), 0);
    rig.nod(2.6, 5.0); // and from up there the list answers at once
    assert_eq!(rig.app.selected_index(), 1);

    let mut rig = Rig::on(SettingRow::WakeMode);
    rig.nod(9.0, 90.0); // down ...
    assert_eq!(rig.app.selected_row(), SettingRow::WakeMode);
    rig.nod(-9.0, 90.0); // ... and straight back up
    rig.rest(0.3);
    assert_eq!(rig.app.selected_row(), SettingRow::WakeMode);
}

#[test]
fn under_a_banner_the_head_moves_nothing() {
    let mut rig = Rig::new();
    rig.sys.hold_still = true;
    rig.nod(10.0, 10.0);
    assert_eq!(rig.app.selected_index(), 0);
    rig.sys.hold_still = false;
    rig.read(0.0);
    rig.nod(2.6, 5.0);
    assert_eq!(rig.app.selected_index(), 1);
}

#[test]
fn walking_holds_the_rows_but_the_crown_still_steps() {
    let mut rig = Rig::new();
    rig.walk(0..240, |_| {});
    assert!(rig.app.tilt().walking());
    let held = rig.app.selected_index();
    rig.walk(240..360, |rig| assert_eq!(rig.app.selected_index(), held));
    assert!(rig.draw().texts().iter().any(|text| text.starts_with("Walking")));
    rig.input(AppInput::CrownRotate(1));
    assert_eq!(rig.app.selected_index(), held + 1);
}

// ---------------------------------------------------------------------------------------
// The picture
// ---------------------------------------------------------------------------------------

/// Was `render_populates_all_10_hit_targets_and_hover_halo`.
#[test]
fn four_large_rows_with_the_chosen_one_in_brackets_and_its_value_at_the_right() {
    let mut rig = Rig::on(SettingRow::DistancePreset);
    rig.sys.brightness = 209;
    rig.tick();
    let frame = rig.draw();

    // Four rows in view, 46 px apart; the chosen one second, at peak and a size up.
    assert_eq!(frame.text("Brightness"), Some((118.0, 32.0, 19, 119)));
    assert_eq!(frame.text("Focus"), Some((118.0, 78.0, 22, 255)));
    assert_eq!(frame.text("Look Around"), Some((118.0, 124.0, 19, 119)));
    assert_eq!(frame.text("Sensitivity"), Some((118.0, 170.0, 19, 119)));
    assert!(frame.text("Auto Wake").is_none_or(|(_, y, ..)| y > 190.0), "the fifth row is out of view");

    // Values at the right; the chosen one between chevrons.
    let pct = std::string::String::from("82%");
    assert_eq!(frame.text(&pct), Some((484.0, 32.0, 19, 119)));
    assert_eq!(frame.text("2.5 m"), Some((462.0, 78.0, 22, 255)));
    assert_eq!(frame.text("Medium"), Some((484.0, 170.0, 19, 119)));

    // Brackets round the whole chosen row.
    assert_eq!(frame.bracket_box(), Some((66.0, 55.0, 496.0, 97.0)));
    // The rail at the left with the caret on the chosen row's stop.
    assert_eq!(frame.caret_y(), Some(76.0));
    assert!(
        frame
            .cmds
            .iter()
            .any(|cmd| matches!(cmd, Cmd::Line { x0, x1, luma: 68, .. } if *x0 == 48.0 && *x1 == 48.0))
    );
    // The brightness meter: a trace of a track and how much of it is lit.
    assert!(frame.cmds.contains(&Cmd::Line { x0: 360.0, y0: 30.0, x1: 440.0, y1: 30.0, w: 2.0, luma: 68 }));
    // One line of words and the place in the list.
    assert_eq!(
        frame.text("Press: adjust  \u{b7}  press twice: back").map(|t| (t.0, t.2, t.3)),
        Some((118.0, 16, 187))
    );
    assert_eq!(frame.text("2 of 17").map(|t| (t.0, t.2)), Some((484.0, 16)));
}

#[test]
fn an_open_value_has_the_brackets_to_itself() {
    let mut rig = Rig::on(SettingRow::DistancePreset);
    rig.input(AppInput::CrownPress);
    let frame = rig.draw();
    let (x0, _, x1, _) = frame.bracket_box().unwrap();
    assert!(x0 > 300.0 && x1 == 496.0, "round the value only: {x0}..{x1}");
    assert_eq!(frame.text("Focus").map(|t| t.3), Some(187), "the label steps back");
    assert!(frame.text("Turn: adjust  \u{b7}  press: done").is_some());
}

#[test]
fn the_list_moves_under_its_window_and_every_row_can_be_reached() {
    let mut rig = Rig::new();
    let mut seen = Vec::new();
    for index in 0..SETTINGS_COUNT {
        rig.rest(0.5);
        assert!(!rig.app.capabilities().continuous_render, "at rest on row {index}");
        let frame = rig.draw();
        let row = SettingRow::ALL[index];
        let (_, y, px, tone) = frame.text(row.label()).expect("the chosen row is in view");
        assert_eq!((px, tone), (22, 255));
        assert!((30.0..=172.0).contains(&y), "{row:?} at {y}");
        assert!((frame.caret_y().unwrap() - (y - 2.0)).abs() < 0.01, "the caret is on it");
        seen.push(row.label());
        rig.input(AppInput::CrownRotate(1));
        if index + 1 < SETTINGS_COUNT {
            assert!(rig.app.capabilities().continuous_render, "the move is eased");
        }
    }
    assert_eq!(seen.len(), SETTINGS_COUNT);
    // The chosen row is second from the top wherever the ends allow.
    rig.app.select_row(SettingRow::LightHome);
    assert_eq!(rig.app.first_in_view(), SettingRow::LightHome.index() - 1);
    rig.app.select_row(SettingRow::StockRollback);
    assert_eq!(rig.app.first_in_view(), SETTINGS_COUNT - ROWS_IN_VIEW);
}

#[test]
fn the_state_hash_follows_what_is_seen() {
    let mut rig = Rig::new();
    let at_rest = rig.hash();
    rig.rest(1.0);
    assert_eq!(rig.hash(), at_rest);
    rig.nod(0.8, 5.0);
    assert_eq!(rig.hash(), at_rest, "inside the dead zone");
    rig.sys.brightness = 100;
    rig.tick();
    let dimmer = rig.hash();
    assert_ne!(dimmer, at_rest);
    rig.sys.dwell_open = true;
    rig.tick();
    assert_ne!(rig.hash(), dimmer);
    let before = rig.hash();
    rig.input(AppInput::CrownPress);
    assert_ne!(rig.hash(), before, "a value opened");
}

/// No boxes, no bitmaps, no stroke under 2 px, text at 16, 19 or 22 px only, and captions never
/// dimmer than the text tier: on every row, and with a value open.
#[test]
fn the_picture_keeps_to_the_panels_rules() {
    let mut rig = Rig::new();
    let mut frames = Vec::new();
    for _ in 0..SETTINGS_COUNT {
        rig.rest(0.5);
        frames.push(rig.draw());
        rig.input(AppInput::CrownPress);
        frames.push(rig.draw());
        rig.input(AppInput::CrownPress);
        rig.cmds.clear();
        rig.input(AppInput::CrownRotate(1));
    }
    for frame in &frames {
        for cmd in &frame.cmds {
            match cmd {
                Cmd::Forbidden(what) => panic!("{what}"),
                Cmd::Stroke { w } => assert!(*w >= 2.0, "{cmd:?}"),
                Cmd::Text { px, luma, .. } => {
                    assert!([16, 19, 22].contains(px), "{cmd:?}");
                    assert!(*px > 16 || *luma >= 187, "{cmd:?}");
                }
                _ => {}
            }
        }
    }
}

/// "Eye fit": three values, one press each, the last of which saves; the head does nothing.
#[test]
fn the_eyes_are_lined_up_on_a_page_of_their_own() {
    let mut rig = Rig::on(SettingRow::EyeFit);
    assert!(rig.draw().text("As it comes").is_some());
    let list = rig.hash();
    rig.input(AppInput::CrownPress);
    assert_eq!((rig.app.fitting(), rig.asked()), (Some(0), None));
    assert_ne!(rig.hash(), list);
    let zero = EyeFit::default();
    let pages = [
        ("Left eye: 0", "Left eye: 2 down", EyeFit { left: 2, ..zero }),
        ("Right eye: 0", "Right eye: 8 up", EyeFit { left: 2, right: -8, ..zero }),
        ("Side to side: 0", "Side to side: 3 closer", EyeFit { left: 2, right: -8, closer: 3 }),
    ];
    for (at, ((name, said, eyes), steps)) in pages.into_iter().zip([2, -20, 3]).enumerate() {
        let frame = rig.draw();
        assert!(frame.text(name).is_some());
        // The frame, and the cross in it, whole for either eye however far it is moved.
        assert!(!frame.cmds.iter().any(|cmd| matches!(cmd, Cmd::Forbidden(_))));
        let lines: Vec<_> = frame.cmds.iter().filter_map(|cmd| if let Cmd::Line { y0, y1, .. } = cmd { Some((*y0, *y1)) } else { None }).collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|(y0, y1)| [y0, y1].iter().all(|y| (9.0..=211.0).contains(*y))));
        rig.input(AppInput::ImuMotion { yaw_deg: 0.0, pitch_deg: -30.0, roll_deg: 0.0, yaw_rate_dps: 0.0, pitch_rate_dps: 0.0, dt_s: DT });
        rig.input(AppInput::CrownRotate(steps));
        assert_eq!(rig.asked(), Some(SettingDelta::SetEyes(eyes)));
        let before = rig.hash();
        rig.sys.eyes = eyes;
        rig.tick();
        assert_ne!(rig.hash(), before);
        assert!(rig.draw().text(said).is_some(), "{said}");
        assert_eq!(rig.app.press_stays(&rig.sys), at == 2, "only the one that saves waits for a second");
        assert!(rig.draw().text(if at == 2 { "Press to save" } else { "Turn until you see one cross, then press" }).is_some());
        rig.input(AppInput::CrownPress);
        assert_eq!(rig.asked(), (at == 2).then_some(SettingDelta::KeepEyes));
    }
    assert_eq!((rig.app.fitting(), rig.app.selected_row()), (None, SettingRow::EyeFit));
    assert!(rig.draw().text("Set").is_some());
    // A press that a second one takes back; and left half way, the list is there again.
    rig.input(AppInput::CrownPress);
    rig.input(AppInput::CrownPress);
    rig.app.undo_press();
    assert_eq!(rig.app.fitting(), Some(0));
    rig.app.on_exit();
    assert_eq!(rig.app.fitting(), None);
}
