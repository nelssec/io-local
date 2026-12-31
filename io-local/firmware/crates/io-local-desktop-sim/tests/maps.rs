//! The pages with a map, as a whole: how much light they put out, and the way back from them.

use io_local_app_dashboard as dashboard;
use io_local_app_hub::MenuTarget;
use io_local_app_sdk::{AppId, DARK_LUX, DashboardActionKind};
use io_local_desktop_sim::IoLocalAppSet;
use io_local_desktop_sim::scenes::render_mono;
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_protocol::notify::NotifyMessage;
use io_local_shell::{IoLocalShell, ShellInput, ShellOutbound};

const ROUTE: &[u8] = b"670 ft\x1fTurn left onto Main St\x1f2.7 mi - 8 min\x1fright onto Oak Ave\x1fto City Library\x1fleft\x1f\x1fd42 mph";

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
}

impl Rig {
    fn run(&mut self) {
        for _ in 0..90 {
            self.shell.tick(1.0 / 60.0, &mut self.apps);
        }
    }
    fn hold(&mut self) {
        self.shell.handle_input(ShellInput::CrownHoldProgress { holding: true, dt_s: 3.0 }, &mut self.apps);
        self.shell.handle_input(ShellInput::CrownLongPressEnd, &mut self.apps);
        self.run();
    }
    fn open_map(&mut self) {
        self.shell.open_menu(&mut self.apps);
        self.run();
        assert!(self.apps.hub.focus(MenuTarget::App(AppId::Nav)));
        self.shell.handle_input(ShellInput::CrownShortPress, &mut self.apps);
        self.run();
        assert_eq!(self.shell.active_app(), AppId::Nav);
    }
    /// All the light of the page, as a share of the whole display lit.
    fn light(&mut self, lux: u16) -> f32 {
        self.shell.system_mut().ambient_lux = lux;
        self.run();
        let mut backend = SoftBackend::without_font();
        render_mono(&mut self.shell, &mut self.apps, &mut backend);
        let sum: u64 = backend.pixels().iter().map(|&px| u64::from(px)).sum();
        sum as f32 / (backend.pixels().len() as f32 * 255.0)
    }
}

// One test: the dashboard's board is one static.
#[test]
fn a_map_is_never_brighter_than_the_dashboard_and_there_is_always_a_way_back_from_it() {
    dashboard::reset();
    let mut apps = IoLocalAppSet::new();
    apps.nav = io_local_app_nav::NavApp::new_standby();
    let mut shell = IoLocalShell::new_active(&mut apps);
    let sys = shell.system_mut();
    (sys.ble_connected, sys.hour, sys.minute) = (true, 9, 41);
    shell.set_home(AppId::Dashboard, &mut apps);
    let mut rig = Rig { shell, apps };
    dashboard::update_feed(dashboard::FIELD_AGENDA, b"540 570 - Stand-up\n690 750 - Design review\n840 900 - Supplier call");
    for (at, todo) in ["Send the drawing", "Book flights", "Renew the permit"].iter().enumerate() {
        dashboard::update(dashboard::FIELD_TODO, at as u8, 3, 1, todo.as_bytes());
    }
    let page = rig.light(220);

    // The middle of a city, with a route through it.
    let mut roads = Vec::new();
    for at in (20..=212).step_by(9) {
        roads.push(format!("2{at:02x}14{at:02x}e6"));
        roads.push(format!("314{at:02x}e6{at:02x}"));
    }
    for (at, road) in roads.iter().enumerate() {
        dashboard::update(dashboard::FIELD_NAV_ROAD, at as u8, roads.len() as u8, 1, road.as_bytes());
    }
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"8074007f");
    dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"8074a074a0a0d0a0");
    dashboard::update_feed(dashboard::FIELD_NAV, ROUTE);
    rig.run();
    assert!(rig.apps.dashboard().drives());
    for page_of in ["driving screen", "Navigation page"] {
        if page_of == "Navigation page" {
            rig.open_map();
        }
        let (day, night) = (rig.light(220), rig.light(DARK_LUX - 1));
        eprintln!("{page_of}: {day:.4} by day, {night:.4} in the dark, the dashboard {page:.4}");
        assert!(day <= page && night <= 0.6 * day, "{page_of}: {day} {night} {page}");
        // Set low by hand it is the same look, whatever the light.
        rig.shell.system_mut().brightness = 60;
        assert_eq!(rig.light(220), night);
        rig.shell.system_mut().brightness = 200;
    }
    rig.shell.system_mut().ambient_lux = 220;

    // A press there opens the menu at once, and a second quick one chooses nothing in it.
    rig.shell.drain_outbound();
    rig.shell.handle_input(ShellInput::CrownFirstPress, &mut rig.apps);
    rig.shell.handle_input(ShellInput::CrownDoubleClick, &mut rig.apps);
    assert!(rig.shell.drain_outbound().is_empty());
    rig.run();
    // A press on its row changes how the wearer travels at once: it waits for no second one.
    let row = rig.apps.nav.menu_rows().iter().position(|row| *row == "I am on foot").unwrap();
    (0..row).for_each(|_| rig.shell.handle_input(ShellInput::CrownRotate(1), &mut rig.apps));
    rig.shell.handle_input(ShellInput::CrownFirstPress, &mut rig.apps);
    let pressed = |out: &ShellOutbound| matches!(out, ShellOutbound::SendDashboardAction(action) if action.kind == DashboardActionKind::Map && action.arg == 2);
    assert_eq!(rig.shell.drain_outbound().iter().filter(|out| pressed(out)).count(), 1);
    // The second of two quick ones changes nothing back.
    rig.shell.handle_input(ShellInput::CrownDoubleClick, &mut rig.apps);
    assert!(!rig.shell.drain_outbound().iter().any(|out| pressed(out)));
    assert_eq!(rig.shell.active_app(), AppId::Nav);

    // Held on the Navigation page: the dashboard itself, not the driving screen in its place.
    rig.hold();
    assert_eq!(rig.shell.active_app(), AppId::Dashboard);
    assert!(!rig.apps.dashboard().drives() && !dashboard::board().nav().is_empty());
    // The turn comes as a banner over it.
    let near = [ROUTE, b"\x1f1"].concat();
    let banner = dashboard::update_for_banner(dashboard::FIELD_NAV, 0, 0, 0, &near).unwrap();
    rig.shell.on_notify_message(NotifyMessage::Toast(io_local_shell::own_card_toast(banner.title, &banner.words, banner.ms)));
    rig.run();
    assert!(rig.shell.toast().is_presenting());
    // A press puts it away.
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.run();
    // The route is there on its page, and is over when the phone says so.
    rig.open_map();
    dashboard::update_feed(dashboard::FIELD_NAV, b"");
    rig.hold();

    // Another route is in front; held once it is the dashboard, with the display still on.
    dashboard::update_feed(dashboard::FIELD_NAV, ROUTE);
    rig.run();
    assert!(rig.apps.dashboard().drives());
    rig.hold();
    assert!(!rig.apps.dashboard().drives() && rig.shell.power_state() == io_local_shell::PowerState::Active);
    dashboard::reset();
}
