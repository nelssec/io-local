use std::string::String as StdString;
use std::vec::Vec as StdVec;

use io_local_anim::DefaultAnimBank;
use io_local_app_sdk::{AppInput, DashboardAction, DashboardActionKind, IoLocalApp, ShellCmd, ShellCmdQueue, SystemSnapshot};
use io_local_icons::Icon;
use io_local_ui::{
    HitTable, RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, Tilt25D,
};

use crate::NavApp;

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum DrawCmd {
    Clear(u8),
    SetEye(f32, f32),
    SetDepth(f32),
    SetClip(Option<RectF>),
    FillRect {
        r: RectF,
        radius: f32,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    StrokeRect {
        r: RectF,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    FillLinearGradRect {
        r: RectF,
        luma0: u8,
        luma1: u8,
        alpha0: u8,
        alpha1: u8,
        depth: f32,
    },
    FillCircle {
        cx: f32,
        cy: f32,
        r: f32,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    StrokeCircle {
        cx: f32,
        cy: f32,
        r: f32,
        stroke_w: f32,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    StrokeArc {
        cx: f32,
        cy: f32,
        r: f32,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    StrokeLine {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        stroke_w: f32,
        round_caps: bool,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    FillPoly {
        pts: StdVec<(f32, f32)>,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    StrokePolyline {
        pts: StdVec<(f32, f32)>,
        stroke_w: f32,
        closed: bool,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    DrawIcon {
        icon: Icon,
        cx: f32,
        cy: f32,
        size: f32,
        rot_rad: f32,
        luma: u8,
        alpha: u8,
        depth: f32,
    },
    DrawText {
        text: StdString,
        x: f32,
        y: f32,
        size_px: u8,
        luma: u8,
        alpha: u8,
        align: TextAlign,
        depth: f32,
    },
    EdgeFade(f32, f32, f32, f32),
}

#[derive(Default)]
struct MockBackend {
    cmds: StdVec<DrawCmd>,
    current_depth: f32,
}

impl MockBackend {
    fn new() -> Self {
        Self::default()
    }

    fn assert_all_finite(&self) {
        for cmd in &self.cmds {
            match cmd {
                DrawCmd::FillRect { r, depth, .. }
                | DrawCmd::StrokeRect { r, depth, .. }
                | DrawCmd::FillLinearGradRect { r, depth, .. } => {
                    assert!(
                        r.x.is_finite()
                            && r.y.is_finite()
                            && r.w.is_finite()
                            && r.h.is_finite()
                            && depth.is_finite(),
                        "non-finite rect cmd: {cmd:?}"
                    );
                }
                DrawCmd::StrokeLine {
                    x0,
                    y0,
                    x1,
                    y1,
                    stroke_w,
                    depth,
                    ..
                } => {
                    assert!(
                        x0.is_finite()
                            && y0.is_finite()
                            && x1.is_finite()
                            && y1.is_finite()
                            && stroke_w.is_finite()
                            && depth.is_finite(),
                        "non-finite line cmd: {cmd:?}"
                    );
                }
                DrawCmd::FillPoly { pts, depth, .. }
                | DrawCmd::StrokePolyline { pts, depth, .. } => {
                    assert!(depth.is_finite());
                    for &(x, y) in pts {
                        assert!(x.is_finite() && y.is_finite(), "non-finite poly pt: {cmd:?}");
                    }
                }
                DrawCmd::DrawIcon {
                    cx,
                    cy,
                    size,
                    rot_rad,
                    depth,
                    ..
                } => {
                    assert!(
                        cx.is_finite()
                            && cy.is_finite()
                            && size.is_finite()
                            && rot_rad.is_finite()
                            && depth.is_finite(),
                        "non-finite icon cmd: {cmd:?}"
                    );
                }
                DrawCmd::DrawText { x, y, depth, .. } => {
                    assert!(
                        x.is_finite() && y.is_finite() && depth.is_finite(),
                        "non-finite text cmd: {cmd:?}"
                    );
                }
                DrawCmd::EdgeFade(l, r, t, b) => {
                    assert!(l.is_finite() && r.is_finite() && t.is_finite() && b.is_finite());
                }
                _ => {}
            }
        }
    }
}

impl RenderBackend for MockBackend {
    fn clear(&mut self, luma: u8) {
        self.cmds.push(DrawCmd::Clear(luma));
    }

    fn set_eye(&mut self, eye_sign: f32, parallax_scale: f32) {
        self.cmds.push(DrawCmd::SetEye(eye_sign, parallax_scale));
    }

    fn set_depth(&mut self, depth_px: f32) {
        self.current_depth = depth_px;
        self.cmds.push(DrawCmd::SetDepth(depth_px));
    }

    fn set_clip(&mut self, clip: Option<RectF>) {
        self.cmds.push(DrawCmd::SetClip(clip));
    }

    fn set_tilt(&mut self, _tilt: Tilt25D) {}

    fn fill_rect(&mut self, r: RectF, radius: f32, luma: u8, alpha: u8) {
        self.cmds.push(DrawCmd::FillRect {
            r,
            radius,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn stroke_rect(&mut self, r: RectF, _radius: f32, _stroke_w: f32, luma: u8, alpha: u8) {
        self.cmds.push(DrawCmd::StrokeRect {
            r,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn fill_linear_grad_rect(
        &mut self,
        r: RectF,
        _radius: f32,
        _p0: (f32, f32),
        _p1: (f32, f32),
        luma0: u8,
        luma1: u8,
        alpha0: u8,
        alpha1: u8,
    ) {
        self.cmds.push(DrawCmd::FillLinearGradRect {
            r,
            luma0,
            luma1,
            alpha0,
            alpha1,
            depth: self.current_depth,
        });
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, luma: u8, alpha: u8) {
        self.cmds.push(DrawCmd::FillCircle {
            cx,
            cy,
            r,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, stroke_w: f32, luma: u8, alpha: u8) {
        self.cmds.push(DrawCmd::StrokeCircle {
            cx,
            cy,
            r,
            stroke_w,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn stroke_arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        _start_rad: f32,
        _sweep_rad: f32,
        _stroke_w: f32,
        luma: u8,
        alpha: u8,
    ) {
        self.cmds.push(DrawCmd::StrokeArc {
            cx,
            cy,
            r,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        stroke_w: f32,
        round_caps: bool,
        luma: u8,
        alpha: u8,
    ) {
        self.cmds.push(DrawCmd::StrokeLine {
            x0,
            y0,
            x1,
            y1,
            stroke_w,
            round_caps,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn fill_poly(&mut self, pts: &[(f32, f32)], luma: u8, alpha: u8) {
        self.cmds.push(DrawCmd::FillPoly {
            pts: pts.to_vec(),
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn stroke_polyline(
        &mut self,
        pts: &[(f32, f32)],
        stroke_w: f32,
        closed: bool,
        luma: u8,
        alpha: u8,
    ) {
        self.cmds.push(DrawCmd::StrokePolyline {
            pts: pts.to_vec(),
            stroke_w,
            closed,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn draw_icon(
        &mut self,
        icon: Icon,
        cx: f32,
        cy: f32,
        size: f32,
        rot_rad: f32,
        luma: u8,
        alpha: u8,
    ) {
        self.cmds.push(DrawCmd::DrawIcon {
            icon,
            cx,
            cy,
            size,
            rot_rad,
            luma,
            alpha,
            depth: self.current_depth,
        });
    }

    fn draw_text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        size_px: u8,
        luma: u8,
        alpha: u8,
        align: TextAlign,
    ) {
        self.cmds.push(DrawCmd::DrawText {
            text: text.into(),
            x,
            y,
            size_px,
            luma,
            alpha,
            align,
            depth: self.current_depth,
        });
    }

    fn draw_text_sweep(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        size_px: u8,
        _progress_01: f32,
        _feather_px: f32,
        bright_luma: u8,
        _dim_luma: u8,
        alpha: u8,
        align: TextAlign,
    ) {
        self.draw_text(text, x, y, size_px, bright_luma, alpha, align);
    }

    fn measure_text(&self, text: &str, size_px: u8) -> (f32, f32) {
        let mut w = 0.0f32;
        for ch in text.chars() {
            w += if ch.is_ascii() {
                (size_px as f32) * 0.56
            } else {
                size_px as f32
            };
        }
        (w, size_px as f32)
    }

    fn apply_radial_dim(&mut self, _cx: f32, _cy: f32, _outer_r: f32, _inner_factor: f32, _alpha: u8) {}

    fn apply_edge_fade(&mut self, left: f32, right: f32, top: f32, bottom: f32) {
        self.cmds.push(DrawCmd::EdgeFade(left, right, top, bottom));
    }
}

/// What the phone sends is one for the whole program: one test at a time, from nothing.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let held = ONE.lock().unwrap_or_else(|broken| broken.into_inner());
    io_local_app_dashboard::reset();
    held
}

#[test]
fn with_no_route_the_streets_turn_with_the_head_and_draw_only_when_they_change() {
    use io_local_app_dashboard as phone;
    use io_local_ui::motion::MotionPolicy;
    let mut anim = DefaultAnimBank::new();
    let mut app = NavApp::new_standby();
    let mut sys = SystemSnapshot::default();
    (sys.ble_connected, sys.motion) = (true, MotionPolicy::Full);
    let texts = |app: &mut NavApp, sys: &SystemSnapshot, anim: &mut DefaultAnimBank| -> StdVec<StdString> {
        let mut backend = MockBackend::new();
        app.render(&mut StereoPainter::new(&mut backend), sys, anim, &mut HitTable::new());
        backend.assert_all_finite();
        backend.cmds.iter().filter_map(|cmd| if let DrawCmd::DrawText { text, .. } = cmd { Some(text.clone()) } else { None }).collect()
    };
    let hash = |app: &NavApp| {
        let mut hasher = StateHasher::new();
        app.state_hash(&mut hasher);
        hasher.finish()
    };
    let _alone = alone();
    app.on_enter(&sys);
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    let today = texts(&mut app, &sys, &mut anim);
    assert_eq!(today, ["Not navigating", "Syncs when navigation starts on your phone"]);
    assert_eq!(app.look_in_ms(), None);
    (sys.compass_deg, sys.compass_true) = (Some(350), true);
    phone::update_feed(phone::FIELD_NAV_POSE, b"80807f00");
    phone::update(phone::FIELD_NAV_ROAD, 0, 1, 1, b"180008080ff80");
    phone::update_feed(phone::FIELD_NAV, b"\x1fMain St\x1f\x1f\x1f\x1fmap");
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert!(texts(&mut app, &sys, &mut anim).contains(&"Main St".into()));
    let mut cmds = ShellCmdQueue::new();
    let before = hash(&app);
    app.on_input(AppInput::CrownRotate(1), &sys, &mut anim, &mut cmds);
    assert_ne!(hash(&app), before);
    app.on_input(AppInput::CrownRotate(-1), &sys, &mut anim, &mut cmds);
    assert!(cmds.is_empty() && hash(&app) == before, "a turn only draws the map closer or further");
    assert_eq!((app.turned_deg(), app.look_in_ms(), app.capabilities().continuous_render), (-10.0, Some(1000), false));
    assert!(!app.capabilities().uses_imu_spatial, "the motion sensor is left at rest");

    // The compass wavers: nothing is drawn. The head turns through north: the short way, and still again.
    let still = hash(&app);
    sys.compass_deg = Some(353);
    app.tick(1.0, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert_eq!(hash(&app), still);
    sys.compass_deg = Some(20);
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert!(app.capabilities().continuous_render && app.turned_deg() < 0.0 && hash(&app) != still);
    let mut ticks = 0;
    while app.capabilities().continuous_render {
        app.tick(1.0 / 60.0, &sys, &mut anim, &mut ShellCmdQueue::new());
        ticks += 1;
        assert!(ticks < 90, "it goes on turning");
    }
    assert!((app.turned_deg() - 20.0).abs() < 0.01, "{}", app.turned_deg());
    // While things are to hold still, as on a walk, it is turned at once.
    (sys.compass_deg, sys.motion) = (Some(180), MotionPolicy::Reduced);
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert!(!app.capabilities().continuous_render && (app.turned_deg().abs() - 180.0).abs() < 0.01);

    // A route: the same page with the next turn over it. And then what the phone sends goes.
    phone::update_feed(phone::FIELD_NAV_ROUTE, b"80808090a090");
    phone::update_feed(phone::FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft");
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert!(texts(&mut app, &sys, &mut anim).contains(&"Turn left".into()));
    let shown = texts(&mut app, &sys, &mut anim);
    assert!(shown.contains(&"670 ft".into()) && shown.contains(&"Walking - compass".into()), "{shown:?}");
    phone::update_feed(phone::FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1fd42 mph");
    let shown = texts(&mut app, &sys, &mut anim);
    assert!(["42", "mph", "Driving - compass"].iter().all(|word| shown.contains(&(*word).into())), "{shown:?}");
    phone::update_feed(phone::FIELD_NAV_POSE, b"");
    phone::update_feed(phone::FIELD_NAV, b"\x1fOpen Lens on your phone to see the map\x1f\x1f\x1f\x1fmap");
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert_eq!(texts(&mut app, &sys, &mut anim), ["Not navigating", "Open Lens on your phone to see the map"]);
    phone::update_feed(phone::FIELD_NAV, b"");
    app.tick(0.02, &sys, &mut anim, &mut ShellCmdQueue::new());
    assert_eq!((texts(&mut app, &sys, &mut anim), app.look_in_ms()), (today, None));
}

#[test]
fn a_press_on_the_map_opens_a_menu_and_one_more_does_what_it_says() {
    use io_local_app_dashboard as phone;
    let mut anim = DefaultAnimBank::new();
    let mut app = NavApp::new_standby();
    let mut sys = SystemSnapshot::default();
    sys.ble_connected = true;
    let _alone = alone();
    app.on_enter(&sys);
    let mut put = |app: &mut NavApp, input: AppInput| -> StdVec<ShellCmd> {
        let mut cmds = ShellCmdQueue::new();
        app.on_input(input, &sys, &mut anim, &mut cmds);
        cmds.iter().cloned().collect()
    };
    let hash = |app: &NavApp| {
        let mut hasher = StateHasher::new();
        app.state_hash(&mut hasher);
        hasher.finish()
    };
    let choose = |app: &mut NavApp, put: &mut dyn FnMut(&mut NavApp, AppInput) -> StdVec<ShellCmd>, row: &str| {
        assert!(put(app, AppInput::CrownPress).is_empty(), "the menu opens");
        let at = app.menu_rows().iter().position(|words| *words == row).unwrap_or_else(|| panic!("{row}: {:?}", app.menu_rows()));
        for _ in 0..at {
            put(app, AppInput::CrownRotate(1));
        }
        put(app, AppInput::CrownPress)
    };
    let sent = |cmds: &[ShellCmd]| match cmds {
        [ShellCmd::SendDashboardAction(DashboardAction { kind: DashboardActionKind::Map, arg, .. })] => Some(*arg),
        _ => None,
    };

    // With nothing from the phone there is still a way out, by one press more.
    assert!(!app.press_stays(&sys), "opening it waits for nothing");
    let still = hash(&app);
    assert!(put(&mut app, AppInput::CrownPress).is_empty());
    assert_ne!(hash(&app), still);
    assert!(app.press_stays(&sys));
    put(&mut app, AppInput::CrownRotate(1));
    assert!(matches!(put(&mut app, AppInput::CrownPress).as_slice(), [ShellCmd::CloseApp]));

    phone::update_feed(phone::FIELD_NAV, b"w\x1fMain St\x1f\x1f\x1f\x1fmap");
    assert_eq!(sent(&choose(&mut app, &mut put, "I am in a car")), Some(2));
    assert_eq!(app.menu_rows().as_slice(), ["Find a place", "I am in a car", "Dashboard"]);

    // Closer, to the end and no further; in a car it is as it was there.
    app.tick(0.02, &sys, &mut DefaultAnimBank::new(), &mut ShellCmdQueue::new());
    let hashes = [0; 5].map(|_| {
        put(&mut app, AppInput::CrownRotate(-3));
        hash(&app)
    });
    assert!(hashes[0] != hashes[1] && hashes[1] != hashes[2] && hashes[2] == hashes[3] && hashes[3] == hashes[4]);
    assert_eq!(app.page.zoom(), 4);
    phone::update_feed(phone::FIELD_NAV, b"d42 mph\x1f\x1f\x1f\x1f\x1fmap");
    assert_eq!(app.page.zoom(), 1);
    phone::update_feed(phone::FIELD_NAV, b"w\x1f\x1f\x1f\x1f\x1fmap");
    assert_eq!(app.page.zoom(), 4);

    // In a car there is the display without a map. The phone is told, and it stays lit while it moves.
    phone::update_feed(phone::FIELD_NAV, b"d42 mph\x1f\x1f\x1f\x1f\x1fmap");
    assert_eq!((app.map_page(), app.stays_awake()), (0x11, false));
    assert!(choose(&mut app, &mut put, "Speed and bends").is_empty());
    app.tick(0.02, &sys, &mut DefaultAnimBank::new(), &mut ShellCmdQueue::new());
    assert_eq!((app.map_page(), app.stays_awake(), app.look_in_ms()), (0x21, true, None));
    // Nothing there to bring closer: two turns are the way back to the dashboard, as elsewhere.
    let mut cmds = ShellCmdQueue::new();
    for now_ms in [5_000, 5_600, 6_200] {
        let sys = SystemSnapshot { now_ms, ble_connected: true, ..SystemSnapshot::default() };
        app.on_input(AppInput::CrownRotate(1), &sys, &mut DefaultAnimBank::new(), &mut cmds);
    }
    assert!(matches!(cmds.as_slice(), [ShellCmd::CloseApp, ..]));
    phone::update_feed(phone::FIELD_NAV, b"d0 mph\x1f\x1f\x1f\x1f\x1fmap");
    let later = SystemSnapshot { now_ms: 30_000, ble_connected: true, ..SystemSnapshot::default() };
    app.tick(0.02, &later, &mut DefaultAnimBank::new(), &mut ShellCmdQueue::new());
    assert!(!app.stays_awake(), "parked");
    // On foot it is the map, whatever was chosen for the car.
    phone::update_feed(phone::FIELD_NAV, b"w\x1f\x1f\x1f\x1f\x1fmap");
    assert_eq!(app.map_page(), 0x11);

    phone::update_feed(phone::FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1fd42 mph\x1f\x1ftl");
    app.tick(0.02, &sys, &mut DefaultAnimBank::new(), &mut ShellCmdQueue::new());
    assert!(app.stays_awake(), "a route is under way");
    // The menu stands still while what is under it goes on.
    put(&mut app, AppInput::CrownPress);
    assert_eq!(app.menu_rows().as_slice(), ["Find a place", "Map", "Road ahead", "I am on foot", "End the route", "Dashboard"]);
    let still = hash(&app);
    phone::update_feed(phone::FIELD_NAV, b"600 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1fd43 mph\x1f\x1ftl");
    app.tick(0.02, &sys, &mut DefaultAnimBank::new(), &mut ShellCmdQueue::new());
    assert_eq!(hash(&app), still);
    put(&mut app, AppInput::CrownRotate(1));
    put(&mut app, AppInput::CrownPress);
    assert_eq!(app.map_page(), 0x11);
    assert_eq!(sent(&choose(&mut app, &mut put, "End the route")), Some(4));
    phone::reset();
}
