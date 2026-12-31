use heapless::String;
use io_local_anim::DefaultAnimBank;
use io_local_app_sdk::{
    AppCapabilities, AppId, AppInput, AppRegistry, HoldUse, SettingDelta, ShellCmd, ShellCmdQueue,
    SystemSnapshot,
};
use io_local_icons::Icon;
use io_local_protocol::AppPayload;
use io_local_protocol::music::{MusicControl, MusicMessage};
use io_local_protocol::notify::{
    NotificationDismiss, NotificationToast, NotifyAppKind, NotifyMessage,
};
use io_local_protocol::system::{
    ClockSync, EyeFit, HandoffCmd, OwnSettings, PhoneState, SettingsSync, SystemMessage, WakeMode,
};
use io_local_ui::{
    DirtyTracker, HitTable, RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, Tilt25D,
    VIEWPORT_CX, VIEWPORT_CY, depth, luma,
};

use crate::*;

// ============================================================================
// Mock RenderBackend & AppRegistry for Deterministic Host Testing
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct RecordedStrokeLine {
    x0: f32,
    y0: f32,
    x1: f32,
    luma: u8,
    depth: f32,
}

#[derive(Default)]
struct RecordingBackend {
    clears: usize,
    text_draws: std::vec::Vec<(std::string::String, f32, f32, f32, u8)>,
    icon_draws: std::vec::Vec<(Icon, f32, f32, f32, u8)>,
    radial_dims: std::vec::Vec<(f32, f32, f32, f32, f32)>,
    fill_rects: std::vec::Vec<(RectF, f32, u8, u8, f32)>,
    fill_circles: std::vec::Vec<(f32, f32, f32, u8, u8, f32)>,
    stroke_lines: std::vec::Vec<RecordedStrokeLine>,
    icon_sizes: std::vec::Vec<(Icon, f32)>,
    arcs: usize,
    cur_depth: f32,
    eye_sign: f32,
    parallax_scale: f32,
}

impl RenderBackend for RecordingBackend {
    fn clear(&mut self, _luma: u8) {
        self.clears += 1;
    }

    fn set_eye(&mut self, eye_sign: f32, parallax_scale: f32) {
        self.eye_sign = eye_sign;
        self.parallax_scale = parallax_scale;
    }

    fn set_depth(&mut self, depth_px: f32) {
        self.cur_depth = depth_px;
    }

    fn set_clip(&mut self, _clip: Option<RectF>) {}
    fn set_tilt(&mut self, _tilt: Tilt25D) {}
    fn fill_rect(&mut self, r: RectF, radius: f32, luma: u8, alpha: u8) {
        self.fill_rects
            .push((r, radius, luma, alpha, self.cur_depth));
    }
    fn stroke_rect(&mut self, _r: RectF, _radius: f32, _stroke_w: f32, _luma: u8, _alpha: u8) {}
    fn fill_linear_grad_rect(
        &mut self,
        _r: RectF,
        _radius: f32,
        _p0: (f32, f32),
        _p1: (f32, f32),
        _luma0: u8,
        _luma1: u8,
        _alpha0: u8,
        _alpha1: u8,
    ) {
    }
    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, luma: u8, alpha: u8) {
        self.fill_circles
            .push((cx, cy, r, luma, alpha, self.cur_depth));
    }
    fn stroke_circle(
        &mut self,
        _cx: f32,
        _cy: f32,
        _r: f32,
        _stroke_w: f32,
        _luma: u8,
        _alpha: u8,
    ) {
    }
    fn stroke_arc(
        &mut self,
        _cx: f32,
        _cy: f32,
        _r: f32,
        _start_rad: f32,
        _sweep_rad: f32,
        _stroke_w: f32,
        _luma: u8,
        _alpha: u8,
    ) {
        self.arcs += 1;
    }
    fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        _y1: f32,
        _stroke_w: f32,
        _round_caps: bool,
        luma: u8,
        _alpha: u8,
    ) {
        self.stroke_lines.push(RecordedStrokeLine {
            x0,
            y0,
            x1,
            luma,
            depth: self.cur_depth,
        });
    }
    fn fill_poly(&mut self, _pts: &[(f32, f32)], _luma: u8, _alpha: u8) {}
    fn stroke_polyline(
        &mut self,
        _pts: &[(f32, f32)],
        _stroke_w: f32,
        _closed: bool,
        _luma: u8,
        _alpha: u8,
    ) {
    }
    fn draw_icon(
        &mut self,
        icon: Icon,
        cx: f32,
        cy: f32,
        size: f32,
        _rot_rad: f32,
        _luma: u8,
        alpha: u8,
    ) {
        self.icon_draws.push((icon, cx, cy, self.cur_depth, alpha));
        self.icon_sizes.push((icon, size));
    }
    fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        _size_px: u8,
        _luma: u8,
        alpha: u8,
        _align: TextAlign,
    ) {
        self.text_draws
            .push((std::string::String::from(text), x, y, self.cur_depth, alpha));
    }
    fn draw_text_sweep(
        &mut self,
        _text: &str,
        _x: f32,
        _y: f32,
        _size_px: u8,
        _progress_01: f32,
        _feather_px: f32,
        _bright_luma: u8,
        _dim_luma: u8,
        _alpha: u8,
        _align: TextAlign,
    ) {
    }
    fn measure_text(&self, text: &str, size_px: u8) -> (f32, f32) {
        let chars = text.chars().count() as f32;
        (chars * (size_px as f32) * 0.65, size_px as f32)
    }
    fn apply_radial_dim(&mut self, cx: f32, cy: f32, outer_r: f32, inner_factor: f32, _alpha: u8) {
        self.radial_dims
            .push((cx, cy, outer_r, inner_factor, self.cur_depth));
    }
    fn apply_edge_fade(&mut self, _left: f32, _right: f32, _top: f32, _bottom: f32) {}
}

struct MockRegistry {
    /// A route's driving screen on the dashboard.
    drives: bool,
    entered: std::vec::Vec<AppId>,
    exited: std::vec::Vec<AppId>,
    rendered_last_frame: std::vec::Vec<AppId>,
    received_inputs: std::vec::Vec<(AppId, AppInput)>,
    protocol_count: usize,
    nav_continuous: bool,
    hosted_allow_nod: bool,
    hub_counter: u32,
    pending_cmd: Option<ShellCmd>,
    followed: bool,
    /// What a press does cannot be taken back.
    stays: bool,
    /// What a long press does in the home app, until it has done it.
    hold_use: HoldUse,
    /// The view each `on_enter` was given, in order.
    views: std::vec::Vec<Option<io_local_app_sdk::DashboardView>>,
}

impl Default for MockRegistry {
    fn default() -> Self {
        Self {
            entered: std::vec::Vec::new(),
            exited: std::vec::Vec::new(),
            rendered_last_frame: std::vec::Vec::new(),
            received_inputs: std::vec::Vec::new(),
            protocol_count: 0,
            nav_continuous: true,
            drives: false,
            hosted_allow_nod: true,
            hub_counter: 0,
            pending_cmd: None,
            followed: false,
            stays: true,
            hold_use: HoldUse::Sleep,
            views: std::vec::Vec::new(),
        }
    }
}

impl AppRegistry for MockRegistry {
    fn map_page(&self, id: AppId) -> u8 {
        match id {
            AppId::Nav => 1,
            AppId::Dashboard if self.drives => 3,
            _ => 0,
        }
    }

    fn stays_awake(&self, _id: AppId) -> bool {
        self.followed
    }

    fn press_stays(&self, _id: AppId, _sys: &SystemSnapshot) -> bool {
        self.stays
    }

    fn hold_use(&self, _id: AppId) -> HoldUse {
        self.hold_use
    }

    fn held(&mut self, _id: AppId) -> bool {
        let own = matches!(self.hold_use, HoldUse::NewTopic | HoldUse::ClearAll);
        if own {
            self.hold_use = HoldUse::FirstScreen;
        }
        own
    }

    fn go_home(&mut self, _id: AppId, _sys: &SystemSnapshot, _cmds: &mut ShellCmdQueue) -> bool {
        core::mem::take(&mut self.hold_use) == HoldUse::FirstScreen
    }

    fn capabilities(&self, id: AppId) -> AppCapabilities {
        match id {
            AppId::Prompter => AppCapabilities::default(),
            AppId::Hub => AppCapabilities {
                imu_pointer: false,
                uses_imu_spatial: true,
                continuous_render: false,
                allow_nod_confirm: false,
            },
            AppId::Nav => AppCapabilities {
                imu_pointer: false,
                uses_imu_spatial: true,
                continuous_render: self.nav_continuous,
                allow_nod_confirm: false,
            },
            AppId::Hosted => AppCapabilities {
                imu_pointer: false,
                uses_imu_spatial: true,
                continuous_render: false,
                allow_nod_confirm: self.hosted_allow_nod,
            },
            AppId::Music => AppCapabilities {
                imu_pointer: false,
                uses_imu_spatial: false,
                continuous_render: false,
                allow_nod_confirm: false,
            },
            AppId::Settings => AppCapabilities {
                imu_pointer: false,
                uses_imu_spatial: true,
                continuous_render: false,
                allow_nod_confirm: false,
            },
            AppId::Dashboard => AppCapabilities::default(),
        }
    }

    fn on_enter(&mut self, id: AppId, sys: &SystemSnapshot) {
        self.entered.push(id);
        self.views.push(sys.launch_view);
    }

    fn on_exit(&mut self, id: AppId) {
        self.exited.push(id);
    }

    fn on_input(
        &mut self,
        id: AppId,
        input: AppInput,
        _sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        self.received_inputs.push((id, input));
        if id == AppId::Hub && matches!(input, AppInput::CrownRotate(_)) {
            self.hub_counter += 1;
        }
        if let Some(cmd) = self.pending_cmd.take() {
            let _ = cmds.push(cmd);
        }
    }

    fn on_protocol(
        &mut self,
        payload: &AppPayload,
        _sys: &SystemSnapshot,
        cmds: &mut ShellCmdQueue,
    ) {
        self.protocol_count += 1;
        if let AppPayload::Music(MusicMessage::Control(ctrl)) = payload {
            let _ = cmds.push(ShellCmd::SendMusicControl(*ctrl));
        }
    }

    fn tick(
        &mut self,
        _id: AppId,
        _dt_s: f32,
        _sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _cmds: &mut ShellCmdQueue,
    ) {
    }

    fn state_hash(&self, id: AppId, hasher: &mut StateHasher) {
        hasher.write_u8(id.as_u8());
        if id == AppId::Hub {
            hasher.write_u32(self.hub_counter);
        }
    }

    fn render<B: RenderBackend>(
        &mut self,
        id: AppId,
        painter: &mut StereoPainter<'_, B>,
        _sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _hits: &mut HitTable<32>,
    ) {
        self.rendered_last_frame.push(id);
        painter.draw_text(
            id.label(),
            VIEWPORT_CX,
            VIEWPORT_CY,
            16,
            luma::TEXT,
            255,
            TextAlign::Center,
        );
    }
}

fn hs<const N: usize>(s: &str) -> String<N> {
    let mut out = String::new();
    let _ = out.push_str(s);
    out
}

fn sample_toast(id: u32, app: NotifyAppKind, ttl_ms: u16) -> NotificationToast {
    NotificationToast {
        id,
        app,
        ttl_ms,
        sender: hs("微信 · 张三"),
        preview: hs("在复兴中路路口等你，到了发消息！"),
        icon_16x16: None,
    }
}

fn step_and_render(
    shell: &mut IoLocalShell,
    reg: &mut MockRegistry,
    backend: &mut RecordingBackend,
    steps: usize,
    dt_s: f32,
) {
    for _ in 0..steps {
        shell.tick(dt_s, reg);
        if shell.needs_render(reg) {
            reg.rendered_last_frame.clear();
            let mut painter = StereoPainter::new(backend);
            shell.render(&mut painter, reg);
        }
    }
}

// ============================================================================
// 1. Glance Split-Slide Wake -> Idle Auto-Sleep -> should_power_display() == false
// ============================================================================

#[test]
fn glance_split_slide_wake_idle_auto_sleep_power_gate() {
    let mut shell = IoLocalShell::new();
    let mut reg = MockRegistry::default();
    let mut backend = RecordingBackend::default();

    // Initially powered off with zero redraws
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.should_power_display());
    assert!(!shell.needs_render(&reg));

    // Seed an unread icon and a live footer hint for Glance
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        1,
        NotifyAppKind::WeChat,
        4500,
    )));
    shell.toast.clear_immediate(); // isolate pure Glance bar timing
    shell.system_mut().live_music_hint = hs("前方120m右转 · 复兴中路");

    // WakeGesture -> enters Glance with split-slide entrance
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Glance);
    assert!(shell.should_power_display());
    assert!(shell.needs_render(&reg));
    assert!((shell.glance().left_offset_x() - (-GLANCE_SLIDE_OFFSET_PX)).abs() < 1e-3);
    assert!((shell.glance().right_offset_x() - GLANCE_SLIDE_OFFSET_PX).abs() < 1e-3);

    // Mid-entrance (~0.08s): EaseOutExpo moves quickly (> 40% already) and symmetrically!
    shell.tick(0.08, &mut reg);
    let left_mid = shell.glance().left_offset_x();
    let right_mid = shell.glance().right_offset_x();
    assert!(left_mid > -GLANCE_SLIDE_OFFSET_PX && left_mid < 0.0);
    assert!(right_mid < GLANCE_SLIDE_OFFSET_PX && right_mid > 0.0);
    assert!((left_mid + right_mid).abs() < 1e-4);
    assert!(shell.glance().opacity() > 0.4);

    // Finish entrance (0.40s total) & render final settled frame
    step_and_render(&mut shell, &mut reg, &mut backend, 25, 0.016);
    assert_eq!(shell.power_state(), PowerState::Glance);
    assert!(shell.glance().left_offset_x().abs() < 1e-3);
    assert!(shell.glance().right_offset_x().abs() < 1e-3);
    assert!((shell.glance().opacity() - 1.0).abs() < 1e-3);
    assert!(
        backend
            .icon_draws
            .iter()
            .any(|(ic, ..)| *ic == Icon::WeChat)
    );
    assert!(
        backend
            .text_draws
            .iter()
            .any(|(t, ..)| t.contains("前方120m右转"))
    );

    // Static Glance settles to zero GPU redraws while waiting for 4.5s timeout!
    assert!(!shell.needs_render(&reg));

    // Advance past 4.5s total idle time -> transitions to Off while slide-out plays
    for _ in 0..270 {
        shell.tick(0.016, &mut reg);
        if shell.power_state() == PowerState::Off {
            break;
        }
    }
    assert_eq!(shell.power_state(), PowerState::Off);
    // Display MUST stay powered while exit slide-out animation is still running!
    assert!(shell.should_power_display());
    assert!(shell.glance().is_animating());

    // Step midway through slide-out and verify left/right slide OUT nonlinearly + fade out
    shell.tick(0.10, &mut reg);
    assert!(shell.glance().left_offset_x() < -1.0);
    assert!(shell.glance().right_offset_x() > 1.0);
    assert!(shell.glance().opacity() < 0.95);
    assert!(shell.should_power_display());

    // Let exit animation complete -> display powers completely off with zero redraws!
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.should_power_display());
    assert!(!shell.needs_render(&reg));
}

#[test]
fn glance_promotes_smoothly_to_active_on_crown_or_temple_tap() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_glance();
    assert_eq!(shell.power_state(), PowerState::Glance);

    shell.handle_input(ShellInput::TempleTap, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert!(shell.transitions().is_active());
    assert_eq!(reg.entered, vec![AppId::Hub]);

    // Also verify CrownRotate wakes Glance -> Active
    let mut reg2 = MockRegistry::default();
    let mut shell2 = IoLocalShell::new_glance();
    shell2.handle_input(ShellInput::CrownRotate(1), &mut reg2);
    assert_eq!(shell2.power_state(), PowerState::Active);
    assert_eq!(reg2.entered, vec![AppId::Hub]);
}

// ============================================================================
// 2. Unconditional ShakeSleep Even with Toast + App Open
// ============================================================================

#[test]
fn shake_sleep_unconditionally_sleeps_from_app_and_toast() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // Open Nav app, and pop down a NotificationToast
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        42,
        NotifyAppKind::WeChat,
        4500,
    )));
    step_and_render(&mut shell, &mut reg, &mut backend, 10, 0.016);

    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Nav);
    assert!(shell.toast().is_visible());

    // Unconditional ShakeSleep!
    shell.handle_input(ShellInput::ShakeSleep, &mut reg);

    // Immediately transitions to Off, clears toast, plays collapse
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.toast().is_visible());
    assert!(!shell.toast().is_presenting());
    assert!(!shell.pointer().enabled);
    assert!(shell.transitions().is_sleep_collapsing());
    assert!(shell.should_power_display());

    // Let brisk shake-damped collapse settle (~0.22s) -> display powers completely off!
    step_and_render(&mut shell, &mut reg, &mut backend, 25, 0.016);
    assert!(!shell.transitions().is_active());
    assert!(!shell.should_power_display());
    assert!(!shell.needs_render(&reg));
}

// ============================================================================
// 4. Long-Press Exit Charge Ring: Early Rebound, End Handoff, Exit App, Sleep Hub
// ============================================================================

#[test]
fn long_press_charge_ring_rebound_exit_handoff_exit_app_and_sleep_hub() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);

    // Start Nav via handoff
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    assert!(shell.system().handoff_active);
    assert_eq!(shell.active_app(), AppId::Nav);
    let _ = shell.drain_outbound();

    // --- Part A: Hold partway (0.40s < 0.85s) and release early -> spring rebound! ---
    for _ in 0..25 {
        shell.handle_input(
            ShellInput::CrownHoldProgress {
                holding: true,
                dt_s: 0.016,
            },
            &mut reg,
        );
        shell.tick(0.016, &mut reg);
    }
    let mid_prog = shell.charge_ring().display_progress();
    let mid_scale = shell.charge_ring().screen_scale();
    assert!(
        mid_prog > 0.75 && mid_prog < 0.90,
        "EaseOutCubic at ~47% should sit smoothly around 0.85 (not stalled at 96%), got {mid_prog}"
    );
    assert!(
        (LONG_PRESS_MIN_SCREEN_SCALE..0.96).contains(&mid_scale),
        "screen should gently scale toward 0.92, got {mid_scale}"
    );
    // Handoff NOT ended because released early
    assert!(shell.system().handoff_active);
    assert_eq!(shell.active_app(), AppId::Nav);

    // Release early and step spring rebound back to 0.0 / 1.0
    shell.handle_input(
        ShellInput::CrownHoldProgress {
            holding: false,
            dt_s: 0.016,
        },
        &mut reg,
    );
    for _ in 0..80 {
        shell.tick(0.016, &mut reg);
    }
    assert!(shell.charge_ring().display_progress() < 0.01);
    assert!((shell.charge_ring().screen_scale() - 1.0).abs() < 0.01);
    assert!(shell.system().handoff_active);

    // --- Part B: Hold full 0.85s while handoff_active -> ends handoff & returns to Hub! ---
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    for _ in 0..60 {
        shell.tick(0.016, &mut reg);
    }
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);

    assert!(!shell.system().handoff_active);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(shell.power_state(), PowerState::Active);
    let out = shell.drain_outbound();
    assert!(out.contains(&ShellOutbound::HandoffEndedByGlasses));

    // --- Part C: Open Apps (non-handoff), hold full 0.85s -> exits to Hub (no handoff msg) ---
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Hosted,
        anchor: (180.0, 120.0),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hosted);
    assert!(!shell.system().handoff_active);
    let _ = shell.drain_outbound();

    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    for _ in 0..60 {
        shell.tick(0.016, &mut reg);
    }
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);

    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.transitions().mode(), ShellTransitionMode::CloseToHub);
    assert!(
        !shell
            .drain_outbound()
            .contains(&ShellOutbound::HandoffEndedByGlasses)
    );

    // --- Part D: Already on Hub, hold full 0.85s -> enters PowerState::Off sleep! ---
    for _ in 0..30 {
        shell.tick(0.016, &mut reg);
    }
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    for _ in 0..60 {
        shell.tick(0.016, &mut reg);
    }
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);

    assert_eq!(shell.power_state(), PowerState::Off);
    for _ in 0..30 {
        shell.tick(0.016, &mut reg);
    }
    assert!(!shell.should_power_display());
}

// ============================================================================
// 5. Ear-Touch Handoff Lifecycle: StartNav -> PauseByPhoneWake -> StopProjection
// ============================================================================

#[test]
fn handoff_start_nav_pause_by_phone_wake_and_stop_projection() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new();
    let mut backend = RecordingBackend::default();

    assert_eq!(shell.power_state(), PowerState::Off);

    // 1. StartNav: wakes directly into Active + Nav with handoff_active = true
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Nav);
    assert!(shell.system().handoff_active);
    assert!(!shell.is_handoff_paused());
    assert_eq!(shell.handoff_app(), Some(AppId::Nav));
    assert!(shell.should_power_display());

    // 2. PauseByPhoneWake: immediately sleeps glasses display (Off) while marking paused
    shell.on_system_message(
        SystemMessage::HandoffCmd(HandoffCmd::PauseByPhoneWake),
        &mut reg,
    );
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(shell.is_handoff_paused());
    assert!(shell.system().handoff_active);
    assert!(shell.phone_screen_on());

    // Settle sleep exit animation -> display physically powers down!
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    assert!(!shell.should_power_display());
    assert!(!shell.needs_render(&reg));

    // 3. StopProjection: clears handoff_active, resets active_app to Hub, stays Off!
    shell.on_system_message(
        SystemMessage::HandoffCmd(HandoffCmd::StopProjection),
        &mut reg,
    );
    assert!(!shell.system().handoff_active);
    assert!(!shell.is_handoff_paused());
    assert_eq!(shell.handoff_app(), None);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.should_power_display());

    // 4. Direct StartMusic -> StopProjection while awake returns cleanly to Hub
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartMusic), &mut reg);
    assert_eq!(shell.active_app(), AppId::Music);
    assert!(shell.system().handoff_active);
    shell.on_system_message(
        SystemMessage::HandoffCmd(HandoffCmd::StopProjection),
        &mut reg,
    );
    assert!(!shell.system().handoff_active);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(shell.power_state(), PowerState::Active);
}

// ============================================================================
// 6. DirtyTracker Power-Saving Render Gate
// ============================================================================

#[test]
fn dirty_tracker_gates_gpu_once_settled_and_wakes_immediately_on_change() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // During initial wake expand transition, needs_render() is true (~60 Hz)
    assert!(shell.needs_render(&reg));
    assert!(shell.recommended_sleep_ms() <= DirtyTracker::DEFAULT_ACTIVE_FRAME_MS);

    // Run until wake transition completes and render settled frame
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);

    // Now static & settled: needs_render() MUST be false so GPU sleeps up to 5000 ms!
    assert!(!shell.has_active_animations());
    assert!(!shell.needs_render(&reg));
    assert_eq!(
        shell.recommended_sleep_ms(),
        DirtyTracker::MAX_IDLE_SLEEP_MS
    );

    // Near minute boundary, recommended_sleep_ms() clamps cleanly for prompt HH:MM rollover
    shell.system_mut().second = 58;
    assert_eq!(shell.recommended_sleep_ms(), 2_000);
    shell.system_mut().second = 59;
    assert!(shell.recommended_sleep_ms() <= 1_000);
    shell.system_mut().second = 0;

    // Additional quiet ticks (not rolling a minute) still require ZERO redraws
    shell.tick(0.25, &mut reg);
    assert!(!shell.needs_render(&reg));

    // 1. State change via app input (CrownRotate updates hub_counter hash) -> flips true immediately!
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    assert!(shell.needs_render(&reg));
    assert_eq!(shell.recommended_sleep_ms(), 0);

    // Render that single dirty frame -> immediately returns to false!
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert!(!shell.needs_render(&reg));

    // 2. State change via inbound ClockSync minute tick -> flips true immediately!
    shell.on_system_message(
        SystemMessage::ClockSync(ClockSync {
            year: 2026,
            month: 12,
            day: 20,
            weekday: 7,
            hour: 18,
            minute: 48,
            second: 0,
        }),
        &mut reg,
    );
    assert!(shell.needs_render(&reg));

    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert!(!shell.needs_render(&reg));

    // 3. Continuous-render foreground app (Nav) keeps needs_render == true at full 60 Hz cadence
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    assert!(!shell.has_active_animations());
    assert!(shell.needs_render(&reg));
    assert_eq!(
        shell.recommended_sleep_ms(),
        DirtyTracker::DEFAULT_ACTIVE_FRAME_MS
    );
}

// ============================================================================
// 7. Additional Coverage: Cross-Page Dual Render, Toast + NodConfirm, TempleFolded, Protocol
// ============================================================================

#[test]
fn an_app_arrives_in_160_ms_and_leaves_in_120_and_a_dark_display_comes_on_whole() {
    let took = |shell: &mut IoLocalShell, reg: &mut MockRegistry| {
        let mut ms = 0;
        while shell.transitions().is_active() {
            shell.tick(0.001, reg);
            ms += 1;
        }
        ms
    };
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    assert!(!shell.transitions().is_active(), "whole from the first picture");
    shell.open_settings(&mut reg);
    assert!((159..=161).contains(&took(&mut shell, &mut reg)));
    shell.open_menu(&mut reg);
    assert!((119..=121).contains(&took(&mut shell, &mut reg)));

    // Off and on again, by a press and by a look: whole, though another app was in front; and
    // what follows the head waits a moment as ever.
    shell.open_settings(&mut reg);
    took(&mut shell, &mut reg);
    shell.set_home(AppId::Dashboard, &mut reg);
    for look in [false, true] {
        shell.open_settings(&mut reg);
        shell.sleep(false);
        shell.tick(1.0, &mut reg);
        assert!(!shell.should_power_display());
        shell.handle_input(if look { ShellInput::WakeGesture } else { ShellInput::CrownFirstPress }, &mut reg);
        shell.tick(0.001, &mut reg);
        assert_eq!((shell.power_state(), shell.active_app()), (PowerState::Active, AppId::Dashboard));
        assert!(!shell.transitions().is_active() && shell.system().hold_still);
        shell.tick(0.3, &mut reg);
        shell.tick(0.001, &mut reg);
        assert!(!shell.system().hold_still);
    }

    // Motion reduced: at once.
    shell.system_mut().motion_full = false;
    shell.open_settings(&mut reg);
    shell.tick(0.001, &mut reg);
    assert!(!shell.transitions().is_active());
}

#[test]
fn spatial_zoom_open_and_inverse_close_render_both_outgoing_and_incoming_apps() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    step_and_render(&mut shell, &mut reg, &mut backend, 25, 0.016);

    // Hub emits OpenApp { Nav, anchor } -> runs SpatialZoom
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Nav,
        anchor: (140.0, 95.0),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Nav);
    assert_eq!(shell.transitions().mode(), ShellTransitionMode::OpenApp);
    assert!((shell.transitions().state().duration() - OPEN_APP_DURATION_S).abs() < 1e-5);

    // Mid-transition frame renders BOTH outgoing Hub and incoming Nav!
    shell.tick(0.10, &mut reg);
    reg.rendered_last_frame.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert_eq!(reg.rendered_last_frame, vec![AppId::Hub, AppId::Nav]);

    // After 0.30s settles, only Nav renders
    step_and_render(&mut shell, &mut reg, &mut backend, 20, 0.016);
    reg.rendered_last_frame.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert_eq!(reg.rendered_last_frame, vec![AppId::Nav]);

    // CloseApp triggers inverse shrink-back transition rendering BOTH incoming Hub & outgoing Nav!
    reg.pending_cmd = Some(ShellCmd::CloseApp);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(shell.transitions().mode(), ShellTransitionMode::CloseToHub);
    assert_eq!(shell.transitions().last_launch_anchor(), (140.0, 95.0));

    shell.tick(0.10, &mut reg);
    reg.rendered_last_frame.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert_eq!(reg.rendered_last_frame, vec![AppId::Hub, AppId::Nav]);
}

#[test]
fn toast_overlay_spring_drop_nod_confirm_and_auto_dismiss() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // Open Apps which opts into `allow_nod_confirm`
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Hosted,
        anchor: (VIEWPORT_CX, VIEWPORT_CY),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);

    // Push incoming 0x15 Toast -> updates unread_apps & slides y: -58 -> 8
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        77,
        NotifyAppKind::Calendar,
        2000,
    )));
    assert_eq!(shell.system().unread_count, 1);
    assert_eq!(shell.system().unread_apps[0], NotifyAppKind::Calendar);
    assert!(shell.toast().is_presenting());
    assert!((shell.toast().current_y() - TOAST_HIDDEN_Y).abs() < 1e-3);

    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    assert!(
        (shell.toast().current_y() - TOAST_VISIBLE_Y).abs() < 1.5,
        "toast should settle near y=8, got {}",
        shell.toast().current_y()
    );

    // NodConfirm while toast is visible dismisses toast and does NOT deliver NodConfirm to Apps!
    reg.received_inputs.clear();
    shell.handle_input(ShellInput::NodConfirm, &mut reg);
    assert!(!shell.toast().is_presenting());
    assert_eq!(shell.toast().last_acknowledged_id(), Some(77));
    assert!(reg.received_inputs.is_empty());

    // NodConfirm when no toast is presenting routes to Apps (allow_nod_confirm == true)
    shell.handle_input(ShellInput::NodConfirm, &mut reg);
    assert_eq!(
        reg.received_inputs,
        vec![(AppId::Hosted, AppInput::NodConfirm)]
    );

    // Verify TTL auto-dismissal & Dismiss(id)
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        88,
        NotifyAppKind::Sms,
        500,
    )));
    assert!(shell.toast().is_presenting());
    for _ in 0..80 {
        shell.tick(0.016, &mut reg);
    }
    assert!(!shell.toast().is_visible());

    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        99,
        NotifyAppKind::Lark,
        4500,
    )));
    shell.on_notify_message(NotifyMessage::Dismiss(NotificationDismiss { id: 99 }));
    assert!(!shell.toast().is_presenting());
}

#[test]
fn temple_folded_performs_immediate_hard_power_cut_and_blocks_inputs() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);

    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        5,
        NotifyAppKind::WeChat,
        4500,
    )));
    assert!(shell.should_power_display());

    // Folding temples cuts display power IMMEDIATELY (zero exit animation!)
    shell.handle_input(ShellInput::TempleFolded(true), &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.should_power_display());
    assert!(!shell.needs_render(&reg));
    assert!(!shell.system().temple_open);

    // Wake gestures & crown presses ignored while folded
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.should_power_display());

    // Unfolding temples allows normal WakeGesture again
    shell.handle_input(ShellInput::TempleFolded(false), &mut reg);
    assert!(shell.system().temple_open);
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Glance);
    assert!(shell.should_power_display());
}

#[test]
fn protocol_forwarding_settings_sync_and_outbound_commands() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let _ = shell.drain_outbound();

    // SettingsSync applies all settings and emits ApplyHardwareSetting::All
    let sync = SettingsSync {
        wake_mode: WakeMode::HeadDown,
        distance_preset: 2,
        brightness: 150,
        parallax_pct: 120,
        light_home: true,
        tap_sensitivity: 2,
        wake_angle_deg: 60,
        debug_hud: true,
        captions_enabled: false,
        translation_enabled: false,
        picture_row: 60,
        brightness_fixed: false,
    };
    shell.on_system_message(SystemMessage::SettingsSync(sync), &mut reg);
    assert_eq!(shell.settings_sync(), sync);
    let outbound = shell.drain_outbound();
    assert!(
        outbound.contains(&ShellOutbound::ApplyHardwareSetting(HardwareSetting::All(
            sync
        )))
    );
    assert!(outbound.contains(&ShellOutbound::SyncSettings(sync)));

    shell.on_system_message(SystemMessage::SettingsRead, &mut reg);
    assert_eq!(
        shell.drain_outbound().as_slice(),
        &[ShellOutbound::SyncSettings(sync)]
    );

    // PhoneState updates battery/charging/BLE state
    shell.on_system_message(
        SystemMessage::PhoneState(PhoneState {
            battery_pct: 64,
            charging: true,
            screen_on: false,
            rssi_dbm: -58,
        }),
        &mut reg,
    );
    assert_eq!(shell.system().phone_battery_pct, 64);
    assert!(shell.system().phone_charging);
    assert!(shell.system().ble_connected);
    assert_eq!(shell.phone_rssi_dbm(), -58);

    // AppPayload forwards to background apps & queues outbound commands
    shell.on_app_payload(
        &AppPayload::Music(MusicMessage::Control(MusicControl::Next)),
        &mut reg,
    );
    assert_eq!(reg.protocol_count, 1);
    let out = shell.drain_outbound();
    assert!(out.contains(&ShellOutbound::SendMusicControl(MusicControl::Next)));
    // Stock rollback via an app's command
    reg.pending_cmd = Some(ShellCmd::UpdateSetting(SettingDelta::RequestStockRollback));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    let out2 = shell.drain_outbound();
    assert!(out2.contains(&ShellOutbound::RequestStockRollback));
}

#[test]
fn dual_eye_stereo_render_with_charge_ring() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // Hold long-press briefly and render dual eyes (+1.0 Left, -1.0 Right)
    shell.handle_input(
        ShellInput::CrownHoldProgress {
            holding: true,
            dt_s: 0.30,
        },
        &mut reg,
    );
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render_eye(&mut painter, 1.0, &mut reg);
    }
    assert!((backend.eye_sign - 1.0).abs() < 1e-6);
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render_eye(&mut painter, -1.0, &mut reg);
    }
    assert!((backend.eye_sign - (-1.0)).abs() < 1e-6);
    assert!((backend.parallax_scale - 1.0).abs() < 1e-6);
    assert!(
        backend.arcs >= 2,
        "charge ring arc should render in both eyes"
    );
    shell.finish_frame(&reg);
}

// ============================================================================
// 8. P0/P1 Regression Tests: Toast Wake from Off, Unclamped Clock, Transitions,
//    Smooth Sleep, Handoff Cleanup & Settings Sync
// ============================================================================

#[test]
fn toast_while_power_off_wakes_display_even_after_10us_tick() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new();
    let mut backend = RecordingBackend::default();

    assert_eq!(shell.power_state(), PowerState::Off);
    assert!(!shell.should_power_display());

    // Inbound 0x15 notification arrives while display is Off
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        101,
        NotifyAppKind::WeChat,
        1500,
    )));
    // Firmware wake tick can be as small as ~10 us right after waking from OS_EVENT_CH!
    shell.tick(0.00001, &mut reg);

    assert!(
        shell.toast().is_visible(),
        "presenting toast must be visible on frame 0 even before y_spring moves 0.5 px"
    );
    assert!(
        shell.should_power_display(),
        "inbound toast MUST wake display from PowerState::Off after a 10 us tick"
    );
    assert!(shell.needs_render(&reg));

    // Toast drops down, presents for TTL, slides out, and then display powers back off cleanly.
    step_and_render(&mut shell, &mut reg, &mut backend, 200, 0.016);
    assert!(!shell.toast().is_visible());
    assert!(!shell.should_power_display());
}

#[test]
fn advance_clock_handles_unclamped_sleep_durations_and_calendar_rollover() {
    let mut shell = IoLocalShell::new();
    shell.system_mut().year = 2024; // leap year
    shell.system_mut().month = 2;
    shell.system_mut().day = 28;
    shell.system_mut().weekday = 3; // Wed
    shell.system_mut().hour = 23;
    shell.system_mut().minute = 30;
    shell.system_mut().second = 10;

    // Sleep for 1h 2m 5.5s (3725.5 s) -> rolls across midnight onto Feb 29 (leap day)!
    shell.advance_clock(3725.5);
    assert_eq!(shell.system().year, 2024);
    assert_eq!(shell.system().month, 2);
    assert_eq!(shell.system().day, 29);
    assert_eq!(shell.system().weekday, 4); // Thu
    assert_eq!(shell.system().hour, 0);
    assert_eq!(shell.system().minute, 32);
    assert_eq!(shell.system().second, 15);
    assert_eq!(shell.uptime_secs(), 3725);

    // Remaining 0.5s carry ticks one more second cleanly
    shell.advance_clock(0.5);
    assert_eq!(shell.system().second, 16);
    assert_eq!(shell.uptime_secs(), 3726);

    // Advance 1 day from Feb 29 -> Mar 1
    shell.advance_clock(86_400.0);
    assert_eq!(shell.system().month, 3);
    assert_eq!(shell.system().day, 1);
    assert_eq!(shell.system().weekday, 5); // Fri

    // Non-finite / negative durations are safely ignored
    shell.advance_clock(-10.0);
    shell.advance_clock(f32::NAN);
    shell.advance_clock(f32::INFINITY);
    assert_eq!(shell.system().day, 1);
}

#[test]
fn charge_ring_ease_out_cubic_and_sleep_collapse_preserves_screen_scale() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // Settle initial wake transition on Hub
    step_and_render(&mut shell, &mut reg, &mut backend, 25, 0.016);

    // Hold for 0.35 s: EaseOutCubic should sit around ~0.79 (visibly progressing, not 95% stalled)
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    shell.tick(0.35, &mut reg);
    let p_350ms = shell.charge_ring().display_progress();
    assert!(
        (0.72..0.84).contains(&p_350ms),
        "expected smooth EaseOutCubic progress (~0.79) at 0.35 s, got {p_350ms}"
    );

    // Complete hold to 0.85 s -> triggers SleepCollapse starting seamlessly from 0.92!
    shell.tick(0.52, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off);
    assert_eq!(
        shell.transitions().mode(),
        ShellTransitionMode::SleepCollapse { shaken: false }
    );
    let frame0_scale = shell.transitions().incoming_visual_props().scale;
    assert!(
        (frame0_scale - LONG_PRESS_MIN_SCREEN_SCALE).abs() < 1e-3,
        "SleepCollapse must start from charge_ring.screen_scale() (0.92), got {frame0_scale}"
    );
    // Charge ring itself is reset so root_props doesn't double-scale
    assert!((shell.charge_ring().screen_scale() - 1.0).abs() < 1e-4);
}

#[test]
fn glance_to_active_via_open_app_and_wake_home_smoothly_exits_glance() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_glance();
    for _ in 0..25 {
        shell.tick(0.016, &mut reg);
    }
    assert!(shell.glance().progress() > 0.95);

    // StartNav promotes Glance -> Active via open_app_internal -> Glance smoothly slides out!
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Nav);
    assert!(
        shell.glance().is_visible() && shell.glance().is_animating(),
        "open_app_internal from Glance must animate Glance out instead of hide_immediate()"
    );

    // Settle, then sleep while still on Nav, wake to Glance, and trigger HandoffCmd::WakeHome
    for _ in 0..25 {
        shell.tick(0.016, &mut reg);
    }
    shell.sleep(false);
    for _ in 0..25 {
        shell.tick(0.016, &mut reg);
    }
    shell.wake_to_glance();
    for _ in 0..25 {
        shell.tick(0.016, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Glance);
    assert_eq!(shell.active_app(), AppId::Nav);
    assert!(shell.glance().progress() > 0.95);

    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::WakeHome), &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert!(
        shell.glance().is_visible() && shell.glance().is_animating(),
        "HandoffCmd::WakeHome from Glance must animate Glance out instead of hide_immediate()"
    );
}

#[test]
fn shake_sleep_and_temple_folded_clear_handoff_and_local_settings_emit_sync() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);

    // 1. ShakeSleep while handoff_active emits HandoffEndedByGlasses + GlassesStatus(handoff=false)
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    assert!(shell.system().handoff_active);
    let _ = shell.drain_outbound();

    shell.handle_input(ShellInput::ShakeSleep, &mut reg);
    assert!(!shell.system().handoff_active);
    assert_eq!(shell.handoff_app(), None);
    let out_shake = shell.drain_outbound();
    assert!(out_shake.contains(&ShellOutbound::HandoffEndedByGlasses));
    assert!(out_shake.iter().any(|ev| matches!(
        ev,
        ShellOutbound::PushGlassesStatus(st) if !st.handoff_active
    )));

    // 2. TempleFolded(true) while handoff_active emits HandoffEndedByGlasses + GlassesStatus
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartMusic), &mut reg);
    assert!(shell.system().handoff_active);
    let _ = shell.drain_outbound();

    shell.handle_input(ShellInput::TempleFolded(true), &mut reg);
    assert!(!shell.system().handoff_active);
    assert_eq!(shell.handoff_app(), None);
    let out_fold = shell.drain_outbound();
    assert!(out_fold.contains(&ShellOutbound::HandoffEndedByGlasses));
    assert!(out_fold.iter().any(|ev| matches!(
        ev,
        ShellOutbound::PushGlassesStatus(st) if !st.handoff_active && !st.worn && !st.screen_on
    )));

    // Unfold and wake for settings sync check
    shell.handle_input(ShellInput::TempleFolded(false), &mut reg);
    shell.wake_to_active(&mut reg);
    let _ = shell.drain_outbound();

    // 3. Local setting change from SettingsApp emits both ApplyHardwareSetting and SyncSettings
    reg.pending_cmd = Some(ShellCmd::UpdateSetting(SettingDelta::ToggleLightHome));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(shell.system().light_home);
    let expected_sync = shell.settings_sync();
    let out_app = shell.drain_outbound();
    assert!(out_app.contains(&ShellOutbound::ApplyHardwareSetting(
        HardwareSetting::LightHome(true)
    )));
    assert!(out_app.contains(&ShellOutbound::SyncSettings(expected_sync)));

    // 4. Inbound SettingsSync from phone returns exact settings readback
    let _ = shell.drain_outbound();
    shell.on_system_message(SystemMessage::SettingsSync(expected_sync), &mut reg);
    let out_inbound = shell.drain_outbound();
    assert!(
        out_inbound
            .iter()
            .any(|ev| matches!(ev, ShellOutbound::SyncSettings(_)))
    );
}

#[test]
fn toast_and_charge_ring_matte_backdrops() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    step_and_render(&mut shell, &mut reg, &mut backend, 35, 0.016);

    // 1. Pop down a Notification Toast -> padded dark matte backdrop is drawn
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        202,
        NotifyAppKind::WeChat,
        4500,
    )));
    step_and_render(&mut shell, &mut reg, &mut backend, 35, 0.016);

    backend.fill_rects.clear();
    backend.text_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    // The banner is a black band right across the lens that nothing shows through, and the
    // page under it is dimmed by black laid over the rest.
    let has_padded_toast_matte = backend.fill_rects.iter().any(|&(r, _, lu, alpha, _)| {
        lu == luma::BG && alpha == 255 && r.x <= 0.0 && r.right() >= 540.0 && r.y <= 0.0 && r.bottom() >= TOAST_H - 0.5
    });
    assert!(has_padded_toast_matte, "a banner must have an opaque black band right across the lens");
    let page_dimmed = backend.fill_rects.iter().any(|&(r, _, lu, alpha, _)| {
        lu == luma::BG && (100..255).contains(&alpha) && r.x <= 0.0 && r.right() >= 540.0 && r.bottom() >= 220.0
    });
    assert!(page_dimmed, "the page under a banner must be dimmed");

    // Clear toast so we isolate Long-Press Charge Ring
    shell.on_notify_message(NotifyMessage::Dismiss(NotificationDismiss { id: 202 }));
    step_and_render(&mut shell, &mut reg, &mut backend, 35, 0.016);

    // 2. Hold Long-Press (0.55 s -> high progress before completion)
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    shell.tick(0.55, &mut reg);
    let p = shell.charge_ring().display_progress();
    assert!(p > 0.85);

    backend.fill_rects.clear();
    backend.fill_circles.clear();
    backend.text_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }

    // Charge ring MUST emit a dark matte circular disk (`r >= 35 px`) and dark matte caption pill
    let has_ring_matte_disk = backend.fill_circles.iter().any(|&(_, _, r, lu, alpha, d)| {
        lu == luma::BG && alpha >= 180 && (d - depth::HOVER).abs() < 1e-3 && r >= 34.0
    });
    assert!(
        has_ring_matte_disk,
        "Charge ring must draw a dark circular matte disk on depth::HOVER"
    );

    let has_caption_matte_pill = backend.fill_rects.iter().any(|&(r, rad, lu, alpha, d)| {
        lu == luma::BG
            && alpha >= 190
            && (d - depth::HOVER).abs() < 1e-3
            && rad >= 8.0
            && r.w >= 60.0
            && r.h >= 16.0
    });
    assert!(
        has_caption_matte_pill,
        "Charge ring must draw a dark matte capsule pill behind its caption on depth::HOVER"
    );
}

#[test]
fn debug_hud_setting_delta_sync_render_and_idle_power_gating() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // Settle initial wake transition on Hub with debug_hud = false (default)
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    assert!(!shell.system().debug_hud);
    assert!(!shell.needs_render(&reg));

    // When debug_hud == false, mutating perf & IMU telemetry MUST NOT wake static idle power gate!
    {
        let sys = shell.system_mut();
        sys.fps_x10 = 512;
        sys.perf_build_us = 4_800;
        sys.perf_gpu_us = 3_600;
        sys.perf_pack_us = 4_000;
        sys.perf_scan_us = 10_700;
        sys.perf_replayed = true;
        sys.perf_atlas_hits = 1_420;
        sys.perf_atlas_misses = 24;
        sys.perf_atlas_evicts = 0;
        sys.imu_yaw_x10 = 123;
        sys.imu_pitch_x10 = -42;
        sys.battery_left_pct = 86;
    }
    // Note: battery_left_pct changed, so render once to absorb battery change, then mutate perf only
    step_and_render(&mut shell, &mut reg, &mut backend, 1, 0.016);
    assert!(!shell.needs_render(&reg));
    {
        let sys = shell.system_mut();
        sys.fps_x10 = 599;
        sys.perf_build_us = 9_200;
        sys.perf_atlas_misses = 99;
        sys.imu_yaw_x10 = -85;
        sys.imu_pitch_x10 = 45;
    }
    assert!(
        !shell.needs_render(&reg),
        "perf/IMU counters must NOT wake GPU when debug_hud == false"
    );

    // Restore exact telemetry for visual verification and open Music app
    {
        let sys = shell.system_mut();
        sys.fps_x10 = 512;
        sys.perf_build_us = 4_800;
        sys.perf_gpu_us = 3_600;
        sys.perf_pack_us = 4_000;
        sys.perf_scan_us = 10_700;
        sys.perf_replayed = true;
        sys.perf_atlas_hits = 1_420;
        sys.perf_atlas_misses = 24;
        sys.perf_atlas_evicts = 0;
        sys.imu_yaw_x10 = 123;
        sys.imu_pitch_x10 = -42;
    }
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Music,
        anchor: (VIEWPORT_CX, VIEWPORT_CY),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    let _ = shell.drain_outbound();

    // ToggleDebugHud via Settings app -> flips true, emits SyncSettings, marks dirty
    reg.pending_cmd = Some(ShellCmd::UpdateSetting(SettingDelta::ToggleDebugHud));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(shell.system().debug_hud);
    assert!(shell.settings_sync().debug_hud);
    assert!(shell.needs_render(&reg));
    let out = shell.drain_outbound();
    assert!(out.contains(&ShellOutbound::SyncSettings(shell.settings_sync())));

    // Render and verify top-left pill + exact 2 ASCII-only lines drawn LAST on depth::ELEVATED
    backend.fill_rects.clear();
    backend.text_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    let last_rect = backend
        .fill_rects
        .last()
        .copied()
        .expect("debug HUD matte pill must be drawn");
    assert_eq!(last_rect.0, RectF::new(6.0, 4.0, 248.0, 26.0));
    assert!((last_rect.1 - 4.0).abs() < 1e-4);
    assert_eq!(last_rect.2, luma::BG);
    assert_eq!(last_rect.3, 180);
    assert!((last_rect.4 - depth::ELEVATED).abs() < 1e-4);

    assert!(backend.text_draws.len() >= 2);
    let l1 = &backend.text_draws[backend.text_draws.len() - 2];
    let l2 = &backend.text_draws[backend.text_draws.len() - 1];
    assert_eq!(l1.0, "51.2FPS B4.8 G3.6 P4.0 S10.7 R1");
    assert!((l1.1 - 11.0).abs() < 1e-4 && (l1.2 - 11.5).abs() < 1e-4);
    assert_eq!(l2.0, "Mus ATL 1420/24/0 IMU +12,-4 86%");
    assert!((l2.1 - 11.0).abs() < 1e-4 && (l2.2 - 23.0).abs() < 1e-4);
    assert!(l1.0.is_ascii() && l2.0.is_ascii());

    // When debug_hud == true, sub-quantization jitter does NOT wake static scenes...
    assert!(!shell.needs_render(&reg));
    shell.system_mut().perf_build_us = 4_950; // same / 500 bucket (9)
    shell.system_mut().imu_yaw_x10 = 124; // same / 5 bucket (24)
    assert!(!shell.needs_render(&reg));
    // ...while meaningful changes DO refresh the HUD!
    shell.system_mut().fps_x10 = 584;
    assert!(shell.needs_render(&reg));
    step_and_render(&mut shell, &mut reg, &mut backend, 1, 0.016);
    assert!(!shell.needs_render(&reg));

    // SetDebugHud(false) via SettingDelta disables HUD and syncs to phone
    let _ = shell.drain_outbound();
    reg.pending_cmd = Some(ShellCmd::UpdateSetting(SettingDelta::SetDebugHud(false)));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(!shell.system().debug_hud);
    let out_off = shell.drain_outbound();
    assert!(out_off.contains(&ShellOutbound::SyncSettings(shell.settings_sync())));

    // Inbound SettingsSync enables debug_hud and returns exact settings readback.
    let mut incoming = shell.settings_sync();
    incoming.debug_hud = true;
    shell.on_system_message(SystemMessage::SettingsSync(incoming), &mut reg);
    assert!(shell.system().debug_hud);
    let out_in = shell.drain_outbound();
    assert!(out_in.contains(&ShellOutbound::SyncSettings(incoming)));

    // Debug HUD hides cleanly during PowerState::Off sleep collapse, and appears in Glance!
    shell.sleep(false);
    backend.text_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert!(
        !backend.text_draws.iter().any(|(t, ..)| t.contains("FPS")),
        "Debug HUD must not render while PowerState::Off"
    );

    step_and_render(&mut shell, &mut reg, &mut backend, 30, 0.016);
    shell.wake_to_glance();
    backend.text_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert!(
        backend.text_draws.iter().any(|(t, ..)| t.contains("FPS")),
        "Debug HUD must render in PowerState::Glance when enabled"
    );
}

#[test]
fn long_press_and_close_app_return_to_hub_invokes_on_enter_hub() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);

    // 1. Open Music from Hub -> on_exit(Hub), on_enter(Music)
    reg.entered.clear();
    reg.exited.clear();
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Music,
        anchor: (180.0, 110.0),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Music);
    assert_eq!(reg.exited, vec![AppId::Hub]);
    assert_eq!(reg.entered, vec![AppId::Music]);

    // Long-press exit from Music -> MUST call on_exit(Music) AND on_enter(AppId::Hub)!
    reg.entered.clear();
    reg.exited.clear();
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    for _ in 0..60 {
        shell.tick(0.016, &mut reg);
    }
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(reg.exited, vec![AppId::Music]);
    assert_eq!(
        reg.entered,
        vec![AppId::Hub],
        "Long-press return to Hub MUST invoke registry.on_enter(AppId::Hub) so HubApp resets focus to Center Clock"
    );

    // 2. Handoff StartNav -> Long-press End Handoff -> MUST call on_exit(Nav) AND on_enter(AppId::Hub)!
    shell.on_system_message(SystemMessage::HandoffCmd(HandoffCmd::StartNav), &mut reg);
    assert_eq!(shell.active_app(), AppId::Nav);
    reg.entered.clear();
    reg.exited.clear();
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    for _ in 0..60 {
        shell.tick(0.016, &mut reg);
    }
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(reg.exited, vec![AppId::Nav]);
    assert_eq!(reg.entered, vec![AppId::Hub]);

    // 3. Open Settings -> ShellCmd::CloseApp -> MUST call on_exit(Settings) AND on_enter(AppId::Hub)!
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Settings,
        anchor: (360.0, 110.0),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Settings);
    reg.entered.clear();
    reg.exited.clear();
    reg.pending_cmd = Some(ShellCmd::CloseApp);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(reg.exited, vec![AppId::Settings]);
    assert_eq!(reg.entered, vec![AppId::Hub]);
}

#[test]
fn stray_discrete_inputs_are_consumed_during_active_long_press_hold() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);

    // Open Music so discrete inputs have a clear target.
    reg.pending_cmd = Some(ShellCmd::OpenApp {
        app: AppId::Music,
        anchor: (200.0, 110.0),
    });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Music);
    reg.received_inputs.clear();

    // Begin holding crown -> stray inputs while charging must be consumed.
    shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
    shell.handle_input(ShellInput::TempleTap, &mut reg);
    shell.handle_input(ShellInput::NodConfirm, &mut reg);
    assert!(reg.received_inputs.is_empty());

    // Complete hold -> returns to Hub; stray inputs before release must still be consumed.
    for _ in 0..60 {
        shell.tick(0.016, &mut reg);
    }
    assert_eq!(shell.active_app(), AppId::Hub);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    assert!(reg.received_inputs.is_empty());

    // After releasing the hold, normal clicks are routed again.
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(reg.received_inputs.len(), 1);
    assert_eq!(reg.received_inputs[0].0, AppId::Hub);
    assert!(matches!(reg.received_inputs[0].1, AppInput::CrownPress));
}

#[test]
fn toast_countdown_progress_bar_animates_smoothly_at_60hz_then_returns_to_idle() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    // Settle initial wake transition on static Hub -> zero idle redraws
    step_and_render(&mut shell, &mut reg, &mut backend, 30, 1.0 / 60.0);
    assert!(!shell.has_active_animations());
    assert!(!shell.needs_render(&reg));
    assert_eq!(
        shell.recommended_sleep_ms(),
        DirtyTracker::MAX_IDLE_SLEEP_MS
    );

    // Push a 2.0 s notification toast and let its slide-in spring settle completely at TOAST_VISIBLE_Y
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        301,
        NotifyAppKind::WeChat,
        2000,
    )));
    step_and_render(&mut shell, &mut reg, &mut backend, 50, 1.0 / 60.0);

    assert!(shell.toast().is_presenting());
    assert!(
        (shell.toast().current_y() - TOAST_VISIBLE_Y).abs() < 1e-3,
        "slide-in spring should already be settled at TOAST_VISIBLE_Y, got {}",
        shell.toast().current_y()
    );
    assert!(shell.toast().remaining_s() > 1.0);

    // Even AFTER the slide-in spring has settled, the bottom countdown hairline MUST keep
    // animation active, mutate the fine-grained state hash every 60 Hz frame, stay at <=16 ms
    // sleep cadence, and shrink smoothly on every frame!
    let mut prev_hash = shell.compute_state_hash(&reg);
    let mut prev_bar_w = f32::INFINITY;
    for frame in 0..20 {
        shell.tick(1.0 / 60.0, &mut reg);
        assert!(
            shell.toast().is_animating(),
            "toast must report is_animating() == true while visibly counting down (frame {frame})"
        );
        assert!(
            shell.has_active_animations(),
            "shell must report has_active_animations() == true during countdown (frame {frame})"
        );
        let cur_hash = shell.compute_state_hash(&reg);
        assert_ne!(
            cur_hash, prev_hash,
            "state hash must invalidate on every 60 Hz frame as bar_w_q4 shrinks (frame {frame})"
        );
        prev_hash = cur_hash;
        assert!(
            shell.needs_render(&reg),
            "needs_render() must be true on every 60 Hz countdown frame (frame {frame})"
        );
        assert!(
            shell.recommended_sleep_ms() <= DirtyTracker::DEFAULT_ACTIVE_FRAME_MS,
            "recommended_sleep_ms() must stay at 60 Hz (<=16 ms) during countdown, got {}",
            shell.recommended_sleep_ms()
        );

        backend.stroke_lines.clear();
        {
            let mut painter = StereoPainter::new(&mut backend);
            shell.render(&mut painter, &mut reg);
        }
        // After rendering, recommended_sleep_ms() must stay at 16 ms (~60 Hz) for smooth pacing.
        assert_eq!(
            shell.recommended_sleep_ms(),
            DirtyTracker::DEFAULT_ACTIVE_FRAME_MS
        );
        // The line that runs out is drawn under the message, at y = TOAST_H - 6, at the Text tier
        let bar_line = backend
            .stroke_lines
            .iter()
            .find(|l| {
                (l.y0 - (TOAST_H - 6.0)).abs() < 0.2
                    && l.luma == luma::TEXT
                    && (l.depth - depth::ELEVATED).abs() < 1e-3
            })
            .expect("bottom TTL countdown hairline must be rendered");
        let bar_w = bar_line.x1 - bar_line.x0;
        assert!(
            bar_w < prev_bar_w - 0.5,
            "countdown hairline must shrink smoothly each frame (prev={prev_bar_w}, cur={bar_w})"
        );
        prev_bar_w = bar_w;
    }

    // Advance through remaining TTL + slide-out until hidden, then confirm clean return to idle!
    step_and_render(&mut shell, &mut reg, &mut backend, 140, 1.0 / 60.0);
    assert!(!shell.toast().is_visible());
    assert!(!shell.toast().is_presenting());
    assert!(!shell.toast().is_animating());
    assert!(!shell.has_active_animations());
    assert!(!shell.needs_render(&reg));
    assert_eq!(
        shell.recommended_sleep_ms(),
        DirtyTracker::MAX_IDLE_SLEEP_MS
    );
}

#[test]
fn toast_renders_merged_16x16_bitmap_icon_and_falls_back_when_none_or_empty() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let mut backend = RecordingBackend::default();

    step_and_render(&mut shell, &mut reg, &mut backend, 30, 1.0 / 60.0);

    // 1. Real 16x16 MSB-first monochrome bitmap with known horizontal runs:
    //    - Row 0:  0b1111_0000_0000_1111 -> 2 merged runs: [0..4), [12..16)
    //    - Row 5:  0b0011_1111_1111_1100 -> 1 merged run:  [2..14)
    //    - Row 15: 0b1000_0000_0000_0001 -> 2 single runs: [0..1), [15..16)
    //    Total: 5 merged `fill_rect` calls (instead of 22 individual pixel rects) and 0 `draw_icon`.
    let mut bits = [0u8; 32];
    bits[0] = 0xF0;
    bits[1] = 0x0F;
    bits[5 * 2] = 0x3F;
    bits[5 * 2 + 1] = 0xFC;
    bits[15 * 2] = 0x80;
    bits[15 * 2 + 1] = 0x01;

    let mut toast_with_bmp = sample_toast(401, NotifyAppKind::WeChat, 4500);
    toast_with_bmp.icon_16x16 = Some(bits);
    shell.on_notify_message(NotifyMessage::Toast(toast_with_bmp));
    step_and_render(&mut shell, &mut reg, &mut backend, 50, 1.0 / 60.0);
    assert!((shell.toast().current_y() - TOAST_VISIBLE_Y).abs() < 1e-3);

    backend.fill_rects.clear();
    backend.icon_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }

    assert!(
        backend.icon_draws.is_empty(),
        "real 16x16 bitmap icon must NOT invoke NotifyAppKind vector icon fallback"
    );

    let bmp_rects: std::vec::Vec<RectF> = backend
        .fill_rects
        .iter()
        .filter_map(|&(r, rad, lu, alpha, d)| {
            if lu == luma::BRIGHT
                && alpha == 255
                && rad.abs() < 1e-4
                && (d - depth::ELEVATED).abs() < 1e-3
            {
                Some(r)
            } else {
                None
            }
        })
        .collect();

    let pitch = TOAST_ICON_PIXEL_PITCH;
    let rect_x = VIEWPORT_CX - TOAST_W * 0.5;
    let icon_cx = rect_x + 11.0;
    let icon_cy = 26.0;
    let ox = icon_cx - 8.0 * pitch;
    let oy = icon_cy - 8.0 * pitch;

    let expected = [
        RectF::new(ox + 0.0 * pitch, oy + 0.0 * pitch, 4.0 * pitch, pitch),
        RectF::new(ox + 12.0 * pitch, oy + 0.0 * pitch, 4.0 * pitch, pitch),
        RectF::new(ox + 2.0 * pitch, oy + 5.0 * pitch, 12.0 * pitch, pitch),
        RectF::new(ox + 0.0 * pitch, oy + 15.0 * pitch, 1.0 * pitch, pitch),
        RectF::new(ox + 15.0 * pitch, oy + 15.0 * pitch, 1.0 * pitch, pitch),
    ];
    assert_eq!(
        bmp_rects.len(),
        expected.len(),
        "expected exactly 5 merged horizontal fill_rect runs, got {bmp_rects:?}"
    );
    for (got, exp) in bmp_rects.iter().zip(expected.iter()) {
        assert!((got.x - exp.x).abs() < 1e-3 && (got.y - exp.y).abs() < 1e-3);
        assert!((got.w - exp.w).abs() < 1e-3 && (got.h - exp.h).abs() < 1e-3);
    }

    // Mutating the 16x16 bitmap invalidates state_hash cleanly
    let hash_a = shell.compute_state_hash(&reg);
    let mut bits_b = bits;
    bits_b[2] = 0xFF;
    let mut toast_b = sample_toast(401, NotifyAppKind::WeChat, 4500);
    toast_b.icon_16x16 = Some(bits_b);
    shell.on_notify_message(NotifyMessage::Toast(toast_b));
    let hash_b = shell.compute_state_hash(&reg);
    assert_ne!(
        hash_a, hash_b,
        "changing icon_16x16 bytes must invalidate state hash"
    );

    // 2. `icon_16x16: None` cleanly falls back to NotifyAppKind vector icon (`Icon::WeChat`)
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(
        402,
        NotifyAppKind::WeChat,
        4500,
    )));
    step_and_render(&mut shell, &mut reg, &mut backend, 50, 1.0 / 60.0);

    backend.fill_rects.clear();
    backend.icon_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert!(
        backend
            .icon_draws
            .iter()
            .any(|&(ic, ..)| ic == Icon::WeChat),
        "icon_16x16: None must fall back to NotifyAppKind vector icon"
    );
    assert!(
        !backend
            .fill_rects
            .iter()
            .any(|&(_, rad, lu, _, d)| lu == luma::BRIGHT
                && rad.abs() < 1e-4
                && (d - depth::ELEVATED).abs() < 1e-3),
        "fallback vector path must not emit bitmap pixel fill_rects"
    );

    // 3. All-zero `Some([0u8; 32])` bitmap also falls back gracefully instead of drawing a blank hole
    let mut empty_bmp_toast = sample_toast(403, NotifyAppKind::Lark, 4500);
    empty_bmp_toast.icon_16x16 = Some([0u8; 32]);
    shell.on_notify_message(NotifyMessage::Toast(empty_bmp_toast));
    step_and_render(&mut shell, &mut reg, &mut backend, 50, 1.0 / 60.0);

    backend.icon_draws.clear();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    assert!(
        backend
            .icon_draws
            .iter()
            .any(|&(ic, ..)| ic == Icon::Message),
        "all-zero icon_16x16 bitmap must fall back cleanly to NotifyAppKind vector icon"
    );
}

#[test]
fn an_open_app_left_alone_turns_the_display_off_unless_it_is_being_followed() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_glance();
    shell.handle_input(ShellInput::TempleTap, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);

    // Touching the crown before the time is up starts the wait again.
    for _ in 0..5 {
        shell.tick(5.0, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Active);
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    for _ in 0..5 {
        shell.tick(5.0, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Active, "25 s after the last touch");
    shell.tick(5.0, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off, "30 s after the last touch");

    // An app that is being followed, a route or a translation, keeps it on.
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    reg.followed = true;
    for _ in 0..60 {
        shell.tick(5.0, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Active);
    reg.followed = false;
    shell.tick(5.0, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off, "it had been left alone all that time");
}

#[test]
fn a_look_can_open_the_dashboard_straight_away_and_it_goes_sooner_than_after_a_touch() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new();
    shell.set_look_opens(Some(AppId::Dashboard));
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Dashboard);
    assert_eq!(reg.entered, vec![AppId::Dashboard]);

    shell.tick(5.0, &mut reg);
    shell.tick(5.0, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active, "10 s after the look");
    shell.tick(5.0, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off, "15 s after the look");

    // A crown report that nothing is held does not keep it up.
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    for _ in 0..3 {
        shell.handle_input(ShellInput::CrownHoldProgress { holding: false, dt_s: 0.02 }, &mut reg);
        shell.tick(4.0, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Off, "12 s after the look");

    // The display loop sleeps for seconds and hands `tick` a sliver of that; the rest arrives
    // as clock time, and counts.
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    assert!(shell.recommended_sleep_ms() <= 5000);
    for _ in 0..3 {
        shell.advance_clock(3.7);
        shell.tick(0.3, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Off, "12 s after the look, mostly asleep");

    // Left in another app, a look still comes back to the dashboard.
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard);
    // Touching it gives it the full time.
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    for _ in 0..5 {
        shell.tick(5.0, &mut reg);
    }
    assert_eq!(shell.power_state(), PowerState::Active, "25 s after the touch");
}

#[test]
fn the_home_app_is_what_the_glasses_start_on_and_wake_to() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.set_home(AppId::Dashboard, &mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard, "at start");

    // Something else is open when the display goes off; a touch brings the dashboard back.
    shell.open_settings(&mut reg);
    assert_eq!(shell.active_app(), AppId::Settings);
    shell.sleep(false);
    shell.tick(5.0, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Off);
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    assert_eq!(shell.active_app(), AppId::Dashboard, "after a touch");

    shell.sleep(false);
    shell.tick(5.0, &mut reg);
    shell.handle_input(ShellInput::WakeGesture, &mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard, "after a look");

    // Closing another app leads back to it, never to the tiles; a long press on it is sleep.
    shell.open_settings(&mut reg);
    assert!(matches!(shell.current_long_press_target(&reg), LongPressTarget::ExitToHub));
    shell.execute_long_press_action(&mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard, "after closing Settings");
    assert!(matches!(shell.current_long_press_target(&reg), LongPressTarget::Sleep));
}

#[test]
fn the_ring_of_a_long_press_says_what_it_will_do_and_goes_on_saying_it_while_it_fades() {
    fn ring(shell: &mut IoLocalShell, reg: &mut MockRegistry) -> Option<(std::string::String, Icon)> {
        let mut backend = RecordingBackend::default();
        shell.render_eye(&mut StereoPainter::new(&mut backend), 1.0, reg);
        let labels = ["Hold to Sleep", "Back to Dashboard", "New Topic", "Clear All", "Back to Home", "End Cast"];
        let text = backend.text_draws.iter().map(|draw| draw.0.clone()).find(|text| labels.contains(&text.as_str()))?;
        Some((text, backend.icon_draws.last().unwrap().0))
    }
    for (hold_use, label, icon) in [
        (HoldUse::FirstScreen, "Back to Dashboard", Icon::AppHome),
        (HoldUse::NewTopic, "New Topic", Icon::Message),
        (HoldUse::ClearAll, "Clear All", Icon::Close),
        (HoldUse::Sleep, "Hold to Sleep", Icon::SleepMoon),
    ] {
        let mut reg = MockRegistry::default();
        let mut shell = IoLocalShell::new_active(&mut reg);
        shell.set_home(AppId::Dashboard, &mut reg);
        shell.tick(1.0, &mut reg);
        reg.hold_use = hold_use;
        let says = Some((label.into(), icon));
        shell.handle_input(ShellInput::CrownLongPressStart, &mut reg);
        shell.tick(0.4, &mut reg);
        assert_eq!(ring(&mut shell, &mut reg), says);
        assert_eq!(reg.hold_use, hold_use, "to look changes nothing");
        shell.tick(0.5, &mut reg);
        let sleeps = hold_use == HoldUse::Sleep;
        assert_eq!(shell.power_state() == PowerState::Off, sleeps, "{label}");
        if !sleeps {
            assert_ne!(reg.hold_use, hold_use, "it is done");
            assert_eq!(ring(&mut shell, &mut reg), says, "while it fades");
            // The next one says what is so by then.
            shell.handle_input(ShellInput::CrownLongPressEnd, &mut reg);
            shell.tick(2.0, &mut reg);
            let next = if hold_use == HoldUse::FirstScreen { LongPressTarget::Sleep } else { LongPressTarget::FirstScreen };
            assert_eq!(shell.current_long_press_target(&reg), next);
        }
    }
}

#[test]
fn a_banner_of_the_glasses_own_wakes_the_display_and_a_press_puts_it_away() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.sleep(false);
    shell.tick(5.0, &mut reg);
    assert!(!shell.should_power_display());

    // A timer that ran out: shown for its ten seconds though the display was off.
    let mut done = sample_toast(io_local_app_sdk::OWN_TOAST_ID, NotifyAppKind::Calendar, 10_000);
    done.sender = hs("Timer done");
    done.preview = hs("pasta");
    shell.on_notify_message(NotifyMessage::Toast(done.clone()));
    assert!(shell.should_power_display() && shell.toast().is_presenting());
    assert_eq!(shell.system().unread_count, 0, "nothing to read later");
    for _ in 0..90 {
        shell.tick(0.1, &mut reg);
    }
    assert!(shell.toast().is_presenting(), "still up after nine seconds");

    // A press puts it away and does nothing else: the display goes off again.
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(!shell.toast().is_presenting());
    assert_eq!(shell.power_state(), PowerState::Off);
    for _ in 0..20 {
        shell.tick(0.1, &mut reg);
    }
    assert!(!shell.should_power_display());

    // Left alone it goes by itself, and a press then is a press as ever.
    shell.on_notify_message(NotifyMessage::Toast(done));
    for _ in 0..120 {
        shell.tick(0.1, &mut reg);
    }
    assert!(!shell.should_power_display());
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);

    // A phone notification is counted, and a press puts it away too: it is read then, as with
    // a nod, and the press does nothing to the page under it.
    let app = shell.active_app();
    shell.on_notify_message(NotifyMessage::Toast(sample_toast(7, NotifyAppKind::Sms, 7000)));
    assert!(shell.toast().is_presenting());
    assert_eq!(shell.system().unread_count, 1);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(!shell.toast().is_presenting());
    assert_eq!(shell.system().unread_count, 0);
    assert_eq!((shell.power_state(), shell.active_app()), (PowerState::Active, app));
}

// ============================================================================
// Banners for cards: over whatever is showing, replaced by a newer one, and as tall as the words
// ============================================================================

/// Ten pixels a character.
fn ten_px(text: &str) -> f32 {
    text.chars().count() as f32 * 10.0
}

#[test]
fn a_card_gets_a_banner_while_the_display_is_on_and_a_newer_one_takes_its_place() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    assert_eq!(shell.power_state(), PowerState::Active);
    shell.on_notify_message(NotifyMessage::Toast(own_card_toast("Card", "Claude: thinking...", 8_000)));
    assert!(shell.toast().is_presenting());
    assert_eq!(shell.toast().active_toast().unwrap().preview.as_str(), "Claude: thinking...");
    // Two seconds on, the answer: the same banner, its words changed and its time begun again.
    for _ in 0..120 {
        shell.tick(1.0 / 60.0, &mut reg);
    }
    assert!(shell.toast().remaining_s() < 6.1);
    let answer = "Claude: The Columbia River is about 1,243 miles long. It starts in the Rocky Mountains of British Columbia, runs through Washington, and reaches the Pacific at Astoria, Oregon.";
    shell.on_notify_message(NotifyMessage::Toast(own_card_toast("Card", answer, 16_000)));
    assert!(shell.toast().is_presenting());
    assert_eq!(shell.toast().active_toast().unwrap().preview.as_str(), answer);
    assert!(shell.toast().remaining_s() > 15.9);
    // It was already down: it does not drop in a second time.
    assert!((shell.toast().current_y() - TOAST_VISIBLE_Y).abs() < 1.5);
    // The glasses' own banner is nothing to read later.
    assert_eq!(shell.system().unread_count, 0);
    // It draws without a fault, and goes by itself when its time is up.
    let mut backend = RecordingBackend::default();
    {
        let mut painter = StereoPainter::new(&mut backend);
        shell.render(&mut painter, &mut reg);
    }
    for _ in 0..(17 * 60) {
        shell.tick(1.0 / 60.0, &mut reg);
    }
    assert!(!shell.toast().is_visible());
}

#[test]
fn a_card_wakes_the_display_when_it_is_asleep() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new();
    assert!(!shell.should_power_display());
    shell.on_notify_message(NotifyMessage::Toast(own_card_toast("Reminder", "Dentist at 4", 8_000)));
    assert!(shell.toast().is_presenting() && shell.should_power_display());
    for _ in 0..(9 * 60) {
        shell.tick(1.0 / 60.0, &mut reg);
    }
    assert!(!shell.toast().is_visible() && !shell.should_power_display());
}

#[test]
fn a_banner_breaks_its_words_between_words_and_grows_to_hold_them() {
    // One line stays one line, the height it always was.
    let lines = wrap_toast_text("Dentist at 4", TOAST_TEXT_W, &ten_px);
    assert_eq!((lines.len(), lines[0].as_str()), (1, "Dentist at 4"));
    assert_eq!(toast_height(1), TOAST_H);
    assert_eq!(toast_height(0), TOAST_H);
    // 160 bytes at 39 characters a line: five lines, every word kept, none wider than the bar.
    let answer = "Claude: The Columbia River is about 1,243 miles long. It starts in British Columbia, runs through Washington, and reaches the Pacific at Astoria in Oregon.";
    let lines = wrap_toast_text(answer, TOAST_TEXT_W, &ten_px);
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert!(lines.iter().all(|line| ten_px(line) <= TOAST_TEXT_W && !line.starts_with(' ') && !line.ends_with(' ')), "{lines:?}");
    assert_eq!(lines.iter().map(|line| line.as_str()).collect::<std::vec::Vec<_>>().join(" "), answer);
    assert_eq!(toast_height(lines.len()), TOAST_H + 4.0 * TOAST_LINE_STEP);
    // More than five lines: five are shown and the last ends in dots, still inside the bar.
    let long = "word ".repeat(60);
    let lines = wrap_toast_text(&long, TOAST_TEXT_W, &ten_px);
    assert_eq!(lines.len(), TOAST_MAX_LINES);
    assert!(lines[TOAST_MAX_LINES - 1].ends_with("...") && ten_px(&lines[TOAST_MAX_LINES - 1]) <= TOAST_TEXT_W, "{lines:?}");
    assert_eq!(toast_height(99), TOAST_H + (TOAST_MAX_LINES - 1) as f32 * TOAST_LINE_STEP);
    // A single word wider than the bar is cut to fit; nothing at all gives no line.
    let lines = wrap_toast_text(&"x".repeat(200), TOAST_TEXT_W, &ten_px);
    assert!(!lines.is_empty() && lines.iter().all(|line| ten_px(line) <= TOAST_TEXT_W), "{lines:?}");
    assert!(wrap_toast_text("   ", TOAST_TEXT_W, &ten_px).is_empty());
    // What goes under a question has a line to itself.
    let lines = wrap_toast_text("how far is the moon? \n Thinking...", TOAST_TEXT_W, &ten_px);
    assert_eq!(lines, ["how far is the moon?", "Thinking..."]);
    // The words of a card are kept whole in the banner, and anything that is not text is left out.
    let toast = own_card_toast("Card", &format!("{}\u{1f}x", "é".repeat(130)), 9_000);
    assert_eq!((toast.id, toast.ttl_ms, toast.sender.as_str()), (io_local_app_sdk::OWN_TOAST_ID, 9_000, "Card"));
    assert_eq!(toast.preview.chars().filter(|c| *c == 'é').count(), 120);
}

/// The app menu: one press from home, and home again by a double press or a long one.
#[test]
fn the_menu_is_one_press_from_home_and_a_double_press_goes_back() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.set_home(AppId::Dashboard, &mut reg);

    // The dashboard answers a press on its resting screen with `OpenMenu`.
    reg.pending_cmd = Some(ShellCmd::OpenMenu);
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
    assert_eq!(reg.exited.last(), Some(&AppId::Dashboard));

    // While it is up the head is read often enough to follow (the menu draws nothing new at
    // rest, so nothing else would wake the loop).
    for _ in 0..120 {
        shell.tick(0.016, &mut reg);
    }
    assert!(shell.recommended_sleep_ms() <= 500);

    shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard, "a double press in the menu is home");

    // At home the first opens the menu and the second is the one that leaves it.
    reg.pending_cmd = Some(ShellCmd::OpenMenu);
    reg.stays = false;
    shell.handle_input(ShellInput::CrownFirstPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
    reg.received_inputs.clear();
    shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
    assert_eq!(reg.received_inputs, [(AppId::Hub, AppInput::CrownPress)]);
    shell.close_to_hub_internal(&mut reg);

    // A long press in the menu is home too, not sleep.
    shell.open_menu(&mut reg);
    assert!(matches!(shell.current_long_press_target(&reg), LongPressTarget::ExitToHub));
    shell.execute_long_press_action(&mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard);
    assert_eq!(shell.power_state(), PowerState::Active);

    // The menu's own way home after eight seconds is `CloseApp`.
    shell.open_menu(&mut reg);
    reg.pending_cmd = Some(ShellCmd::CloseApp);
    shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard);
}

/// Two quick presses lead home from Settings. In an app and on the dashboard they open nothing of the
/// glasses' own; each is a press, but a press that lasts is made once.
#[test]
fn a_double_press_in_settings_is_home_and_elsewhere_no_more_than_presses() {
    let start = |stays: bool| {
        let mut reg = MockRegistry { stays, ..MockRegistry::default() };
        let mut shell = IoLocalShell::new_active(&mut reg);
        shell.set_home(AppId::Dashboard, &mut reg);
        (shell, reg)
    };
    let presses = |reg: &MockRegistry| reg.received_inputs.iter().filter(|(_, input)| *input == AppInput::CrownPress).count();
    // What waits in Settings is not done when it was the first of two.
    for stays in [true, false] {
        let (mut shell, mut reg) = start(stays);
        shell.open_settings(&mut reg);
        shell.handle_input(ShellInput::CrownFirstPress, &mut reg);
        assert_eq!(presses(&reg), usize::from(!stays));
        shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
        assert_eq!((shell.active_app(), presses(&reg)), (AppId::Dashboard, usize::from(!stays)));
    }
    for app in [AppId::Dashboard, AppId::Nav, AppId::Hosted, AppId::Prompter] {
        for (stays, made) in [(true, 1), (false, 2)] {
            let (mut shell, mut reg) = start(stays);
            shell.open_app_internal(app, (VIEWPORT_CX, VIEWPORT_CY), &mut reg);
            shell.handle_input(ShellInput::CrownFirstPress, &mut reg);
            assert_eq!(presses(&reg), 1, "{app:?}: the first acts at once");
            shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
            assert_eq!((shell.active_app(), presses(&reg)), (app, made), "{app:?}");
            assert!(!shell.pointer().enabled);
            // Alone, it is not made again when no second one has come.
            shell.handle_input(ShellInput::CrownFirstPress, &mut reg);
            shell.handle_input(ShellInput::CrownPressSettled, &mut reg);
            assert_eq!(presses(&reg), made + 1, "{app:?}");
        }
    }
    // On a dark display the first turns it on, and the second does nothing.
    let (mut shell, mut reg) = start(false);
    shell.sleep_immediate();
    shell.handle_input(ShellInput::CrownFirstPress, &mut reg);
    shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
    assert_eq!((shell.power_state(), shell.active_app(), presses(&reg)), (PowerState::Active, AppId::Dashboard, 0));
    // With no home app the menu is the bottom of everything.
    let mut reg = MockRegistry { stays: false, ..MockRegistry::default() };
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.handle_input(ShellInput::CrownFirstPress, &mut reg);
    shell.handle_input(ShellInput::CrownDoubleClick, &mut reg);
    assert_eq!(shell.active_app(), AppId::Hub);
}

#[test]
fn the_menu_opens_the_dashboard_at_a_view_for_one_on_enter_only() {
    use io_local_app_sdk::DashboardView;
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.set_home(AppId::Dashboard, &mut reg);
    assert_eq!(reg.views.last(), Some(&None), "home comes up as it always has");

    shell.open_menu(&mut reg);
    reg.pending_cmd = Some(ShellCmd::OpenDashboard(DashboardView::Day));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(shell.active_app(), AppId::Dashboard);
    assert_eq!(reg.entered.last(), Some(&AppId::Dashboard));
    assert_eq!(reg.views.last(), Some(&Some(DashboardView::Day)));
    assert_eq!(shell.system().launch_view, None, "not left in the snapshot");

    // Asked for by the dashboard itself, it is entered again at the view.
    reg.pending_cmd = Some(ShellCmd::OpenDashboard(DashboardView::Todos));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(reg.views.last(), Some(&Some(DashboardView::Todos)));
    assert_eq!(shell.active_app(), AppId::Dashboard);

    // The menu's Dashboard item opens it plainly.
    shell.open_menu(&mut reg);
    reg.pending_cmd = Some(ShellCmd::OpenApp { app: AppId::Dashboard, anchor: (270.0, 70.0) });
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert_eq!(reg.views.last(), Some(&None));
}

#[test]
fn hold_to_open_is_off_until_switched_on() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    assert!(!shell.system().dwell_open);
    reg.pending_cmd = Some(ShellCmd::UpdateSetting(SettingDelta::ToggleDwellOpen));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(shell.system().dwell_open);
    reg.pending_cmd = Some(ShellCmd::UpdateSetting(SettingDelta::ToggleDwellOpen));
    shell.handle_input(ShellInput::CrownShortPress, &mut reg);
    assert!(!shell.system().dwell_open);
}

#[test]
fn the_glasses_own_settings_are_changed_one_at_a_time_from_the_phone_and_answered_whole() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let _ = shell.drain_outbound();
    shell.system_mut().extra_memory_note = 2;
    let as_they_come = OwnSettings {
        look_around: Some(true),
        motion_full: Some(true),
        crown_level: Some(1),
        hold_to_open: Some(false),
        extra_memory: Some(true),
        extra_memory_note: 2,
        eyes: Some(EyeFit::default()),
    };
    // Asked, nothing is changed.
    shell.on_system_message(SystemMessage::OwnSettings(OwnSettings::default()), &mut reg);
    assert_eq!(shell.drain_outbound().as_slice(), &[ShellOutbound::TellOwnSettings(as_they_come)]);
    // One is changed and the others stay. The record Lens writes back is not sent for it.
    let off = OwnSettings { look_around: Some(false), ..OwnSettings::default() };
    shell.on_system_message(SystemMessage::OwnSettings(off), &mut reg);
    let now = OwnSettings { look_around: Some(false), ..as_they_come };
    assert_eq!(shell.drain_outbound().as_slice(), &[ShellOutbound::TellOwnSettings(now)]);
    assert!(!shell.system().look_around && shell.system().motion_full);
    // The crown is told at once.
    let firm = OwnSettings {
        crown_level: Some(2),
        hold_to_open: Some(true),
        motion_full: Some(false),
        extra_memory: Some(false),
        ..OwnSettings::default()
    };
    shell.on_system_message(SystemMessage::OwnSettings(firm), &mut reg);
    let now = OwnSettings { look_around: Some(false), extra_memory_note: 2, eyes: Some(EyeFit::default()), ..firm };
    assert_eq!(
        shell.drain_outbound().as_slice(),
        &[ShellOutbound::ApplyHardwareSetting(HardwareSetting::CrownLevel(2)), ShellOutbound::TellOwnSettings(now)]
    );
    assert!(shell.system().dwell_open && !shell.system().motion_full && shell.system().crown_level == 2);
    // The record Lens writes back at each connection leaves them alone.
    let record = shell.settings_sync();
    shell.on_system_message(SystemMessage::SettingsSync(record), &mut reg);
    assert!(!shell.system().look_around && shell.system().dwell_open && shell.system().crown_level == 2);
}

// ============================================================================
// The time from the host, and alarms
// ============================================================================

const RINGS: Ringing = Ringing { place: 1, minute: 420 };

/// A shell asleep, or with an app open, whose alarm has been up for a second.
fn ringing(open: bool) -> (IoLocalShell, MockRegistry) {
    let mut reg = MockRegistry::default();
    let mut shell = if open { IoLocalShell::new_active(&mut reg) } else { IoLocalShell::new() };
    shell.set_now_ms(10_000);
    shell.set_clock(Some(ClockSync { year: 2026, month: 12, day: 30, weekday: 3, hour: 7, minute: 0, second: 2 }), 0);
    shell.set_alarms(Some(RINGS), Some(420), None);
    shell.tick(0.3, &mut reg);
    shell.set_now_ms(11_000);
    shell.drain_outbound();
    (shell, reg)
}

#[test]
fn a_time_given_by_the_host_is_shown_as_it_is_and_not_counted_on() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let time = ClockSync { year: 2026, month: 12, day: 29, weekday: 2, hour: 21, minute: 5, second: 59 };
    shell.set_clock(Some(time), 900);
    shell.advance_clock(3600.0);
    shell.tick(0.3, &mut reg);
    let sys = shell.system();
    assert_eq!((sys.day, sys.hour, sys.minute, sys.second, sys.clock_known), (29, 21, 5, 59, true));
    let known = shell.compute_state_hash(&reg);
    // Not known: nothing that looks like a time or a date.
    shell.set_clock(None, 0);
    let sys = shell.system();
    assert_eq!((sys.year, sys.month, sys.day, sys.weekday, sys.hour, sys.minute, sys.clock_known), (0, 0, 0, 0, 0, 0, false));
    assert_ne!(shell.compute_state_hash(&reg), known);
}

#[test]
fn an_alarm_puts_the_display_on_and_is_drawn_alone() {
    let (mut shell, mut reg) = ringing(false);
    assert!(shell.should_power_display() && shell.needs_render(&reg));
    let mut backend = RecordingBackend::default();
    let mut painter = StereoPainter::new(&mut backend);
    shell.render(&mut painter, &mut reg);
    let words: std::vec::Vec<_> = backend.text_draws.iter().map(|(text, ..)| text.as_str()).collect();
    assert_eq!(words, ["Alarm 2 \u{b7} 7:00", "Press to stop", "Turn the crown for 9 more minutes"]);
    // Nothing moves: not drawn again until the minute changes.
    for _ in 0..20 {
        shell.set_alarms(Some(RINGS), Some(420), None);
        shell.tick(0.3, &mut reg);
        assert!(!shell.needs_render(&reg));
    }
    // Over with no answer: the display goes off again, as it was.
    shell.set_alarms(None, Some(429), None);
    shell.tick(0.1, &mut reg);
    assert!(!shell.should_power_display());
    // Folded, it is not on whatever rings.
    shell.set_alarms(Some(RINGS), None, None);
    shell.handle_input(ShellInput::TempleFolded(true), &mut reg);
    assert!(!shell.should_power_display());
}

#[test]
fn a_press_stops_an_alarm_and_a_turn_or_a_tap_puts_it_off() {
    use ShellInput::*;
    let hold = |holding| CrownHoldProgress { holding, dt_s: 0.02 };
    for (input, stop) in [(CrownFirstPress, true), (hold(true), true), (CrownRotate(-1), false), (CrownRotate(2), false), (TempleTap, false)] {
        for open in [false, true] {
            let (mut shell, mut reg) = ringing(open);
            shell.handle_input(input, &mut reg);
            let sent = shell.drain_outbound();
            assert!(sent.contains(&ShellOutbound::AnswerAlarm { stop }), "{input:?}");
            assert!(!shell.alarm_is_up());
            // The firmware still says so until it has been told: the page does not come back.
            shell.set_alarms(Some(RINGS), None, None);
            assert!(!shell.alarm_is_up());
            let banner = shell.toast().active_toast().map(|toast| toast.preview.as_str());
            assert_eq!(banner, (!stop).then_some("Again at 7:09"));
            // The next time it is due it is there again.
            shell.set_alarms(None, None, None);
            shell.set_alarms(Some(RINGS), None, None);
            assert!(shell.alarm_is_up());
        }
    }
    // Neither a shake, a nod, a look nor the head answers it.
    let (mut shell, mut reg) = ringing(true);
    for input in [ShakeSleep, NodConfirm, WakeGesture, CrownRotate(0), hold(false), CrownPressSettled] {
        shell.handle_input(input, &mut reg);
        assert!(shell.alarm_is_up() && shell.drain_outbound().is_empty(), "{input:?}");
    }
}

#[test]
fn what_answers_an_alarm_reaches_nothing_under_it() {
    use ShellInput::*;
    let hold = |holding| CrownHoldProgress { holding, dt_s: 0.5 };
    let open = || {
        let (mut shell, mut reg) = ringing(true);
        reg.received_inputs.clear();
        shell.handle_input(CrownRotate(0), &mut reg);
        (shell, reg)
    };
    // A second press and the word that none came; the crown held on; the rest of a turn.
    for (first, rest) in [
        (CrownFirstPress, &[CrownDoubleClick][..]),
        (CrownFirstPress, &[CrownPressSettled]),
        (hold(true), &[hold(true), hold(true), hold(true), hold(false)]),
        (CrownRotate(1), &[CrownRotate(1), CrownRotate(3), CrownRotate(-1)]),
    ] {
        let (mut shell, mut reg) = open();
        shell.handle_input(first, &mut reg);
        shell.drain_outbound();
        for (at, input) in rest.iter().enumerate() {
            shell.set_now_ms(11_000 + 300 * (at as u32 + 1));
            shell.handle_input(*input, &mut reg);
        }
        assert!(reg.received_inputs.is_empty(), "{first:?}: {:?}", reg.received_inputs);
        assert!(shell.drain_outbound().is_empty());
        // What comes after is the page's again.
        shell.set_now_ms(20_000);
        shell.handle_input(CrownRotate(1), &mut reg);
        assert_eq!(reg.received_inputs.len(), 1, "{first:?}");
    }
    // A press already under way as the page comes does not stop an alarm nobody saw.
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.set_now_ms(5_000);
    shell.set_alarms(Some(RINGS), None, None);
    shell.set_now_ms(5_300);
    shell.handle_input(CrownFirstPress, &mut reg);
    assert!(shell.alarm_is_up());
}

mod alert_rules {
    use super::*;
    use io_local_protocol::alerts::{self, AlertKind, AlertRules, AlertRulesMessage, banner_id};

    fn shell(reg: &mut MockRegistry, rules: AlertRules) -> IoLocalShell {
        let mut shell = IoLocalShell::new_active(reg);
        shell.set_home(AppId::Dashboard, reg);
        shell.on_system_message(SystemMessage::AlertRules(AlertRulesMessage::Set(rules)), reg);
        shell.system_mut().hour = 12;
        shell
    }

    fn shows(shell: &mut IoLocalShell, id: u32) -> bool {
        shell.on_notify_message(NotifyMessage::Toast(sample_toast(id, NotifyAppKind::Generic, 9_000)));
        let shows = shell.toast().is_presenting() && shell.toast().active_toast().is_some_and(|toast| toast.id == id);
        shell.on_notify_message(NotifyMessage::Dismiss(io_local_protocol::notify::NotificationDismiss { id }));
        shows
    }

    #[test]
    fn a_held_alert_lights_nothing_and_what_may_come_through_does() {
        let mut reg = MockRegistry::default();
        let rules = AlertRules { hold: alerts::HOLD_MEETING | alerts::HOLD_MIRROR, through: alerts::THROUGH_CALLS, ..AlertRules::DEFAULT };
        let mut shell = shell(&mut reg, rules);
        let (message, call) = (banner_id(1, AlertKind::Other), banner_id(2, AlertKind::Call));
        assert!(shows(&mut shell, message));
        shell.system_mut().doing = alerts::HOLD_MEETING;
        shell.sleep_immediate();
        assert!(!shows(&mut shell, message) && !shell.should_power_display());
        assert!(shows(&mut shell, call));
        // The glasses' own banners are not the phone's to hold.
        assert!(shows(&mut shell, io_local_app_sdk::OWN_TOAST_ID) && shows(&mut shell, 12));
        shell.system_mut().doing = 0;
        assert!(shows(&mut shell, message));
        shell.system_mut().mirroring = true;
        assert!(!shows(&mut shell, message));
        shell.system_mut().mirroring = false;
        shell.system_mut().alerts = AlertRules { quiet: true, from: 11 * 60, to: 13 * 60, ..AlertRules::DEFAULT };
        assert!(!shows(&mut shell, message) && !shows(&mut shell, call));
        // While the time is not known there are no quiet hours.
        shell.system_mut().clock_known = false;
        assert!(shows(&mut shell, message));
        shell.system_mut().clock_known = true;
        shell.system_mut().hour = 13;
        assert!(shows(&mut shell, message));
    }

    #[test]
    fn an_alert_is_held_while_the_teleprompter_is_in_front() {
        let mut reg = MockRegistry::default();
        let rules = AlertRules { hold: alerts::HOLD_TELEPROMPTER, through: alerts::THROUGH_CALLS, ..AlertRules::DEFAULT };
        let mut shell = shell(&mut reg, rules);
        let (message, call) = (banner_id(1, AlertKind::Other), banner_id(2, AlertKind::Call));
        assert!(shows(&mut shell, message));
        shell.open_app_internal(AppId::Prompter, (VIEWPORT_CX, VIEWPORT_CY), &mut reg);
        assert!(!shows(&mut shell, message) && shows(&mut shell, call));
        // Not chosen, it holds nothing; nor with the display off, or another app in front.
        shell.system_mut().alerts.hold = alerts::HOLD_MEETING | alerts::HOLD_NAVIGATION | alerts::HOLD_MIRROR;
        assert!(shows(&mut shell, message));
        shell.system_mut().alerts.hold = alerts::HOLD_TELEPROMPTER;
        shell.sleep_immediate();
        assert!(shows(&mut shell, message));
        shell.open_app_internal(AppId::Dashboard, (VIEWPORT_CX, VIEWPORT_CY), &mut reg);
        assert!(shows(&mut shell, message));
    }

    #[test]
    fn an_alert_shows_for_as_long_as_was_chosen_and_goes_when_it_is_gone_from_the_phone() {
        let mut reg = MockRegistry::default();
        let id = banner_id(7, AlertKind::Call);
        for show_s in [5u8, 7, 10] {
            let mut shell = shell(&mut reg, AlertRules { show_s, ..AlertRules::DEFAULT });
            shell.on_notify_message(NotifyMessage::Toast(sample_toast(id, NotifyAppKind::PhoneCall, 1_000)));
            assert_eq!(shell.toast().active_toast().unwrap().ttl_ms, show_s as u16 * 1000);
            // Told of by its number alone, whatever it was.
            shell.on_notify_message(NotifyMessage::Dismiss(io_local_protocol::notify::NotificationDismiss { id: banner_id(7, AlertKind::Other) }));
            assert!(!shell.toast().is_presenting());
        }
    }

    #[test]
    fn the_rules_are_told_when_asked_for_and_once_set() {
        let mut reg = MockRegistry::default();
        let rules = AlertRules { show_s: 10, look_s: 3, ..AlertRules::DEFAULT };
        let mut shell = shell(&mut reg, rules);
        shell.on_system_message(SystemMessage::AlertRules(AlertRulesMessage::Ask), &mut reg);
        let told = shell.drain_outbound().iter().filter(|out| **out == ShellOutbound::TellAlertRules(rules)).count();
        assert_eq!(told, 2);
    }

    #[test]
    fn the_dashboard_stays_after_a_look_for_as_long_as_was_chosen() {
        for (look_s, stays) in [(alerts::LOOK_AS_IT_COMES, LOOK_SLEEP_S), (3, 3.0), (5, 5.0), (10, 10.0), (15, 15.0), (alerts::LOOK_UNTIL_DISMISSED, alerts::LOOK_LONGEST_S)] {
            let mut reg = MockRegistry::default();
            let mut shell = shell(&mut reg, AlertRules { look_s, ..AlertRules::DEFAULT });
            shell.sleep_immediate();
            shell.handle_input(ShellInput::WakeGesture, &mut reg);
            let mut up = 0.0f32;
            while shell.power_state() == PowerState::Active && up < 700.0 {
                // The loop is told to come back in time to put it out.
                assert!(shell.recommended_sleep_ms() as f32 <= (stays - up).max(0.25) * 1000.0 + 300.0);
                shell.tick(0.25, &mut reg);
                up += 0.25;
            }
            assert!((up - stays).abs() <= 0.5, "{look_s}: {up}");
            // A touch still gives the usual half minute.
            shell.handle_input(ShellInput::WakeGesture, &mut reg);
            shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
            for _ in 0..28 {
                shell.tick(1.0, &mut reg);
            }
            assert_eq!(shell.power_state(), PowerState::Active);
        }
    }
}

#[test]
fn the_phone_is_told_while_the_navigation_page_is_in_front_and_only_then() {
    use io_local_app_sdk::DashboardActionKind as Kind;
    let mut reg = MockRegistry { nav_continuous: false, ..MockRegistry::default() };
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.system_mut().ble_connected = true;
    let mut told = |shell: &mut IoLocalShell, reg: &mut MockRegistry, seconds: u32| -> std::vec::Vec<u8> {
        for _ in 0..seconds * 4 {
            shell.tick(0.25, reg);
        }
        shell.tick(0.02, reg);
        let sent = shell.drain_outbound();
        sent.iter().filter_map(|out| match out {
            ShellOutbound::SendDashboardAction(action) if action.kind == Kind::Map => Some(action.arg),
            _ => None,
        }).collect()
    };
    let centre = (VIEWPORT_CX, VIEWPORT_CY);
    assert_eq!(told(&mut shell, &mut reg, 2), [0u8; 0]);
    shell.open_app_internal(AppId::Nav, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 0), [0u8; 0], "it may only be passed on the way");
    assert!(shell.recommended_sleep_ms() <= 500);
    assert_eq!(told(&mut shell, &mut reg, 1), [1]);
    assert_eq!(told(&mut shell, &mut reg, 15), [0u8; 0]);
    assert_eq!(told(&mut shell, &mut reg, 10), [1], "again after 20 seconds");
    // Another page in front.
    shell.open_app_internal(AppId::Dashboard, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 30), [0]);
    // The display goes dark by itself after half a minute, and at once when the glasses are folded.
    shell.open_app_internal(AppId::Nav, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 40), [1, 1, 0]);
    assert_eq!(shell.power_state(), PowerState::Off);
    shell.open_app_internal(AppId::Nav, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 1), [1]);
    shell.sleep_immediate();
    assert_eq!(told(&mut shell, &mut reg, 0), [0]);
    // With no phone nothing is said; it is when the phone is back.
    shell.system_mut().ble_connected = false;
    shell.open_app_internal(AppId::Nav, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 1), [0u8; 0]);
    shell.system_mut().ble_connected = true;
    assert_eq!(told(&mut shell, &mut reg, 0), [1]);
    // Its end is told once.
    shell.open_app_internal(AppId::Hub, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 2), [0]);
    // A route on the dashboard is told as that, and the Navigation page after it as the other.
    reg.drives = true;
    shell.open_app_internal(AppId::Dashboard, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 2), [3]);
    shell.open_app_internal(AppId::Nav, centre, &mut reg);
    assert_eq!(told(&mut shell, &mut reg, 2), [1]);
}

#[test]
fn the_box_for_hey_claude_goes_at_its_time_however_still_the_head() {
    for (title, longest) in [("Ask", 8.5), ("Card", 24.5)] {
        let mut registry = MockRegistry::default();
        let mut shell = IoLocalShell::new();
        shell.on_notify_message(NotifyMessage::Toast(own_card_toast(title, "Listening...", 8_000)));
        let mut up = 0.0;
        while shell.toast().is_presenting() {
            shell.set_head(Some((0.0, 20.0)));
            shell.tick(0.05, &mut registry);
            up += 0.05;
        }
        assert!(up > longest - 1.0 && up < longest, "{title}: {up}");
    }
}

#[test]
fn the_box_for_hey_claude_wakes_a_dark_display_and_goes_by_itself() {
    let mut registry = MockRegistry::default();
    let mut shell = IoLocalShell::new();
    assert_eq!((shell.power_state(), shell.should_power_display()), (PowerState::Off, false));
    shell.on_notify_message(NotifyMessage::Toast(own_card_toast("Ask", "Listening...", 8_000)));
    assert!(shell.should_power_display() && shell.needs_render(&registry));
    // The question takes its place, and then the answer.
    shell.on_notify_message(NotifyMessage::Toast(own_card_toast("Ask", "how far is the moon? \n Thinking...", 45_000)));
    shell.on_notify_message(NotifyMessage::Toast(own_card_toast("Card", "384,400 km.", 8_000)));
    assert_eq!(shell.toast().active_toast().unwrap().preview.as_str(), "384,400 km.");
    for _ in 0..(60 * 10) {
        shell.tick(1.0 / 60.0, &mut registry);
    }
    // Dark again, in no app.
    assert_eq!((shell.power_state(), shell.should_power_display()), (PowerState::Off, false));
}

mod reading {
    use super::*;
    use crate::toast::hold_s;

    const UP: Option<(f32, f32)> = Some((0.0, 20.0));
    const LEVEL: Option<(f32, f32)> = Some((0.0, 0.0));

    fn at_home(reg: &mut MockRegistry) -> IoLocalShell {
        let mut shell = IoLocalShell::new_active(reg);
        shell.set_home(AppId::Dashboard, reg);
        shell
    }

    fn banner(shell: &mut IoLocalShell, id: u32, preview: &str) {
        let toast = NotificationToast { preview: hs(preview), ..sample_toast(id, NotifyAppKind::Generic, 7_000) };
        shell.on_notify_message(NotifyMessage::Toast(toast));
    }

    /// Seconds until `gone`, with the head as `head` says it is after so many.
    fn lasts(shell: &mut IoLocalShell, reg: &mut MockRegistry, head: impl Fn(f32) -> Option<(f32, f32)>, gone: impl Fn(&IoLocalShell) -> bool) -> f32 {
        let mut up = 0.0;
        while !gone(shell) && up < 100.0 {
            shell.set_head(head(up));
            shell.tick(0.05, reg);
            up += 0.05;
        }
        up
    }

    fn banner_lasts(dark: bool, head: impl Fn(f32) -> Option<(f32, f32)>) -> f32 {
        let mut reg = MockRegistry::default();
        let mut shell = at_home(&mut reg);
        if dark {
            shell.sleep_immediate();
        }
        shell.set_now_ms(1);
        banner(&mut shell, 5, "Running late");
        lasts(&mut shell, &mut reg, head, |shell| !shell.toast().is_presenting())
    }

    #[test]
    fn a_banner_stays_while_it_is_read_and_never_past_the_limit() {
        let near = |got: f32, want: f32| assert!((got - want).abs() < 0.3, "{got}, not {want}");
        let ttl = {
            let mut reg = MockRegistry::default();
            let mut shell = at_home(&mut reg);
            banner(&mut shell, 5, "x");
            shell.toast().active_toast().unwrap().ttl_ms as f32 / 1000.0
        };
        // Not known, level, or looked away: its own time.
        for dark in [false, true] {
            near(banner_lasts(dark, |_| None), ttl);
            near(banner_lasts(dark, |up| Some((up * 10.0, 0.0))), ttl);
            // The head up: until it goes down, or the limit.
            near(banner_lasts(dark, |_| UP), ttl + hold_s(ttl));
            near(banner_lasts(dark, |up| if up < ttl + 3.0 { UP } else { LEVEL }), ttl + 3.0);
            near(banner_lasts(dark, |up| if up < ttl - 2.0 { UP } else { LEVEL }), ttl);
        }
        // Held still and level: only a banner that has the display to itself.
        near(banner_lasts(false, |_| LEVEL), ttl);
        near(banner_lasts(true, |_| LEVEL), ttl + hold_s(ttl));
        // Brought to it in the first second, and then a little unsteady.
        near(banner_lasts(true, |up| Some(if up < 0.8 { (0.0, up * -30.0) } else { (179.0 + (up as i32 % 3) as f32, -24.0) })), ttl + hold_s(ttl));
        near(banner_lasts(true, |up| if up < ttl + 2.0 { LEVEL } else { Some((9.0, 0.0)) }), ttl + 2.0);
        assert!([4.0, 7.0, 16.0, 40.0].iter().all(|s| s + hold_s(*s) <= (s * 3.0).min(30.0f32).max(*s)));
    }

    #[test]
    fn a_turn_holds_the_banner_and_moves_through_a_long_one_to_its_end() {
        let mut reg = MockRegistry::default();
        let mut shell = at_home(&mut reg);
        let mut backend = RecordingBackend::default();
        let long: std::string::String = (0..40).map(|n| std::format!("word{n} ")).collect();
        let long = &long[..230];
        banner(&mut shell, 5, long);
        step_and_render(&mut shell, &mut reg, &mut backend, 2, 0.2);
        let (first, lines) = shell.toast().lines();
        assert!(first == 0 && lines as usize > TOAST_MAX_LINES && !shell.toast().is_at_end(), "{lines}");
        reg.received_inputs.clear();
        for _ in 0..4 {
            shell.tick(1.0, &mut reg);
        }
        shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
        assert_eq!(shell.toast().lines().0, 1);
        // The time begins again.
        for _ in 0..5 {
            shell.tick(1.0, &mut reg);
        }
        assert!(shell.toast().is_presenting());
        // To the end and no further, and back.
        shell.handle_input(ShellInput::CrownRotate(90), &mut reg);
        assert_eq!(shell.toast().lines().0 as usize, lines as usize - TOAST_MAX_LINES);
        assert!(shell.toast().is_at_end());
        // More of the same message leaves the reader where they are; another begins at its start.
        banner(&mut shell, 5, &std::format!("{long} and"));
        assert!(shell.toast().lines().0 > 0);
        shell.handle_input(ShellInput::CrownRotate(-90), &mut reg);
        assert_eq!(shell.toast().lines().0, 0);
        shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
        banner(&mut shell, 6, long);
        assert_eq!(shell.toast().lines().0, 0);
        assert!(!reg.received_inputs.iter().any(|(_, input)| matches!(input, AppInput::CrownRotate(_))), "it reached the page");
        // On a dark display it opens nothing.
        shell.sleep_immediate();
        banner(&mut shell, 7, long);
        shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
        assert_eq!(shell.power_state(), PowerState::Off);
        assert!(shell.toast().is_presenting());
    }

    #[test]
    fn a_long_notification_is_read_to_its_end_before_a_turn_opens_it() {
        let mut reg = MockRegistry::default();
        let mut shell = at_home(&mut reg);
        let mut backend = RecordingBackend::default();
        let long: std::string::String = (0..40).map(|n| std::format!("word{n} ")).collect();
        let id = io_local_protocol::alerts::banner_id(9, io_local_protocol::alerts::AlertKind::Other);
        banner(&mut shell, id, &long[..230]);
        step_and_render(&mut shell, &mut reg, &mut backend, 2, 0.2);
        let turn = |shell: &mut IoLocalShell, reg: &mut MockRegistry, by: i16, anew: bool| {
            if anew {
                shell.handle_input(ShellInput::CrownTurnBegins, reg);
            }
            shell.handle_input(ShellInput::CrownRotate(by), reg);
        };
        // Down: a line further, and its time begins again.
        for _ in 0..4 {
            shell.tick(1.0, &mut reg);
        }
        turn(&mut shell, &mut reg, 1, true);
        assert_eq!(shell.toast().lines().0, 1);
        for _ in 0..5 {
            shell.tick(1.0, &mut reg);
        }
        assert!(shell.toast().is_presenting());
        // The turn that reaches the end stops there, however far it goes on.
        turn(&mut shell, &mut reg, 90, true);
        turn(&mut shell, &mut reg, 5, false);
        assert!(shell.toast().is_presenting() && shell.toast().is_at_end());
        // Up goes back; down again to the end; and only a turn begun there opens it.
        turn(&mut shell, &mut reg, -1, true);
        assert!(shell.toast().is_presenting() && !shell.toast().is_at_end());
        turn(&mut shell, &mut reg, 1, true);
        turn(&mut shell, &mut reg, 1, false);
        assert!(shell.toast().is_presenting());
        turn(&mut shell, &mut reg, 1, true);
        assert!(!shell.toast().is_presenting());
        // A press puts it away from anywhere in it.
        banner(&mut shell, id, &long[..200]);
        step_and_render(&mut shell, &mut reg, &mut backend, 2, 0.2);
        turn(&mut shell, &mut reg, 1, true);
        shell.handle_input(ShellInput::CrownShortPress, &mut reg);
        assert!(!shell.toast().is_presenting());
    }

    #[test]
    fn every_word_of_a_long_message_can_be_brought_up() {
        let measure = |text: &str| text.chars().count() as f32 * 10.0;
        let text: std::string::String = (0..60).map(|n| std::format!("w{n} ")).collect();
        let (_, total) = wrap_toast_window(&text, 200.0, 0, &measure);
        let mut seen = std::string::String::new();
        for first in 0..=total - TOAST_MAX_LINES {
            let (lines, again) = wrap_toast_window(&text, 200.0, first, &measure);
            assert_eq!((again, lines.len()), (total, TOAST_MAX_LINES));
            assert_eq!(lines.last().unwrap().ends_with("..."), first + TOAST_MAX_LINES < total);
            seen.push_str(&lines[0]);
            seen.push(' ');
            if first + TOAST_MAX_LINES == total {
                lines[1..].iter().for_each(|line| { seen.push_str(line); seen.push(' '); });
            }
        }
        assert_eq!(seen, text);
    }

    #[test]
    fn a_look_lasts_while_the_head_stays_up_and_ends_at_its_time_when_it_does_not() {
        let look = |head: fn(f32) -> Option<(f32, f32)>, touched: bool| {
            let mut reg = MockRegistry::default();
            let mut shell = at_home(&mut reg);
            shell.sleep_immediate();
            shell.handle_input(ShellInput::WakeGesture, &mut reg);
            if touched {
                shell.handle_input(ShellInput::CrownRotate(1), &mut reg);
            }
            lasts(&mut shell, &mut reg, head, |shell| shell.power_state() != PowerState::Active)
        };
        let near = |got: f32, want: f32| assert!((got - want).abs() < 0.5, "{got}, not {want}");
        near(look(|_| LEVEL, false), LOOK_SLEEP_S);
        near(look(|_| None, false), LOOK_SLEEP_S);
        near(look(|_| UP, false), 30.0);
        near(look(|up| if up < 20.0 { UP } else { LEVEL }, false), 20.0);
        // Once the crown is used the usual half minute is all there is.
        near(look(|_| UP, true), 30.0);
    }

    #[test]
    fn a_banner_held_past_its_time_wants_no_frames() {
        let mut reg = MockRegistry::default();
        let mut shell = at_home(&mut reg);
        shell.sleep_immediate();
        banner(&mut shell, 5, "Running late");
        while !shell.toast().is_held() {
            shell.set_head(UP);
            shell.tick(0.05, &mut reg);
        }
        assert!(shell.toast().is_presenting() && !shell.toast().is_animating());
        // The bar is drawn once more, run out.
        step_and_render(&mut shell, &mut reg, &mut RecordingBackend::default(), 3, 0.05);
        assert!(shell.toast().is_held() && !shell.needs_render(&reg));
        assert_eq!(shell.recommended_sleep_ms(), 100);
    }
}

#[test]
fn brightness_goes_a_step_at_a_time_up_to_auto() {
    use io_local_app_sdk::{BRIGHTNESS_AUTO, step_brightness};
    // The whole row, a step at a time: up to the brightest, then Auto, and there it stops.
    let mut level = 1;
    let mut row = std::vec![];
    while row.last() != Some(&level) {
        row.push(level);
        level = step_brightness(level, 1);
    }
    assert_eq!(row, [1, 16, 31, 46, 61, 76, 91, 106, 121, 136, 151, 166, 181, 196, 211, 226, 241, 255, BRIGHTNESS_AUTO]);
    assert_eq!([step_brightness(195, 1), step_brightness(225, -1), step_brightness(BRIGHTNESS_AUTO, -1)], [211, 209, 195]);
    assert_eq!([step_brightness(200, 90), step_brightness(200, -90), step_brightness(200, 0)], [255, 15, 200]);
}

/// Tried in Settings, how the eyes are lined up shows at once and is saved only when asked: left
/// before that, the pictures go back. From Lens it is saved as it comes.
#[test]
fn lining_up_the_eyes_shows_at_once_and_is_kept_only_when_saved() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    shell.set_home(AppId::Dashboard, &mut reg);
    shell.open_app_internal(AppId::Settings, (VIEWPORT_CX, VIEWPORT_CY), &mut reg);
    let (tried, none) = (EyeFit { left: 3, right: 0, closer: -2 }, EyeFit::default());
    let shows = |eyes| ShellOutbound::ApplyHardwareSetting(HardwareSetting::Eyes(eyes));
    let told = |shell: &mut IoLocalShell, reg: &mut MockRegistry| {
        shell.on_system_message(SystemMessage::OwnSettings(OwnSettings::default()), reg);
        shell.drain_outbound().iter().find_map(|out| if let ShellOutbound::TellOwnSettings(own) = out { own.eyes } else { None })
    };
    for leave in [|shell: &mut IoLocalShell, reg: &mut MockRegistry| shell.close_to_hub_internal(reg), |shell: &mut IoLocalShell, _: &mut MockRegistry| shell.sleep_immediate()] {
        shell.drain_outbound();
        shell.apply_setting_delta(SettingDelta::SetEyes(EyeFit { left: 1, ..tried }));
        shell.apply_setting_delta(SettingDelta::SetEyes(tried));
        shell.tick(0.1, &mut reg);
        assert_eq!(shell.system().eyes, tried);
        assert_eq!(shell.drain_outbound().last(), Some(&shows(tried)));
        assert_eq!(told(&mut shell, &mut reg), Some(none), "not kept yet");
        leave(&mut shell, &mut reg);
        shell.drain_outbound();
        shell.tick(0.1, &mut reg);
        assert_eq!(shell.system().eyes, none);
        assert_eq!(shell.drain_outbound().as_slice(), &[shows(none)]);
        shell.open_app_internal(AppId::Settings, (VIEWPORT_CX, VIEWPORT_CY), &mut reg);
    }
    shell.drain_outbound();
    shell.apply_setting_delta(SettingDelta::SetEyes(tried));
    shell.apply_setting_delta(SettingDelta::KeepEyes);
    assert_eq!(shell.drain_outbound().as_slice(), &[shows(tried), ShellOutbound::KeepEyes(tried)]);
    shell.close_to_hub_internal(&mut reg);
    shell.tick(0.1, &mut reg);
    assert_eq!((shell.system().eyes, told(&mut shell, &mut reg)), (tried, Some(tried)));
    let eyes = EyeFit { left: 8, right: -8, closer: 4 };
    shell.on_system_message(SystemMessage::OwnSettings(OwnSettings { eyes: Some(eyes), ..OwnSettings::default() }), &mut reg);
    let sent = shell.drain_outbound();
    assert!(sent.starts_with(&[shows(eyes), ShellOutbound::KeepEyes(eyes)]), "{sent:?}");
}

#[test]
fn a_fixed_brightness_stays_fixed_until_auto_is_chosen() {
    let mut reg = MockRegistry::default();
    let mut shell = IoLocalShell::new_active(&mut reg);
    let fixed = io_local_protocol::system::SettingsSync { brightness: 120, brightness_fixed: true, ..shell.settings_sync() };
    shell.on_system_message(SystemMessage::SettingsSync(fixed), &mut reg);
    assert!(shell.settings_sync().brightness_fixed);
    shell.apply_setting_delta(SettingDelta::SetBrightness(105));
    assert!(shell.settings_sync().brightness_fixed, "another level to hold");
    shell.apply_setting_delta(SettingDelta::SetBrightness(io_local_app_sdk::BRIGHTNESS_AUTO));
    assert!(!shell.settings_sync().brightness_fixed);
}
