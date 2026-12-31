//! The ring of a long press says what the hold then does, on each screen of the real dashboard.
//!
//! One test in its own process: the dashboard's board is one for the whole program.

use io_local_app_dashboard::{self as dashboard, View};
use io_local_app_hub::MenuTarget;
use io_local_app_sdk::{AppId, DashboardView};
use io_local_desktop_sim::IoLocalAppSet;
use io_local_shell::{IoLocalShell, LongPressTarget as Target, PowerState, ShellInput};

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    ms: u32,
}

impl Rig {
    fn new() -> Self {
        dashboard::reset();
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        shell.system_mut().ble_connected = true;
        shell.system_mut().agents = true;
        shell.set_home(AppId::Dashboard, &mut apps);
        let mut rig = Self { shell, apps, ms: 10_000 };
        rig.rest(1_000);
        rig
    }
    fn rest(&mut self, ms: u32) {
        for _ in 0..ms / 20 {
            self.ms += 20;
            self.shell.set_now_ms(self.ms);
            self.shell.tick(0.02, &mut self.apps);
            let _ = self.shell.drain_outbound();
        }
    }
    fn open(&mut self, target: MenuTarget) {
        self.shell.open_menu(&mut self.apps);
        self.rest(500);
        assert!(self.apps.hub.focus(target));
        self.shell.handle_input(ShellInput::CrownShortPress, &mut self.apps);
        self.rest(1_000);
    }
    /// What the ring says half way, and holds on to the end.
    fn hold(&mut self) -> Target {
        self.shell.handle_input(ShellInput::CrownLongPressStart, &mut self.apps);
        self.rest(400);
        let says = self.shell.current_long_press_target(&self.apps);
        self.rest(600);
        self.shell.handle_input(ShellInput::CrownLongPressEnd, &mut self.apps);
        self.rest(200);
        says
    }
    fn at(&self) -> (PowerState, AppId, View) {
        (self.shell.power_state(), self.shell.active_app(), self.apps.dashboard().view())
    }
}

const HOME: (PowerState, AppId, View) = (PowerState::Active, AppId::Dashboard, View::Glance);

#[test]
fn the_ring_says_what_the_hold_does_on_each_screen_of_the_dashboard() {
    let mut rig = Rig::new();
    for view in [DashboardView::Todos, DashboardView::Live, DashboardView::Agents, DashboardView::Ask, DashboardView::Translate, DashboardView::Day] {
        rig.open(MenuTarget::View(view));
        assert!(rig.at().1 == AppId::Dashboard && rig.at().2 != View::Glance, "{view:?}");
        assert_eq!((rig.hold(), rig.at()), (Target::FirstScreen, HOME), "{view:?}");
    }
    rig.shell.open_settings(&mut rig.apps);
    rig.rest(1_000);
    assert_eq!((rig.hold(), rig.at()), (Target::ExitToHub, HOME));

    // A conversation is ended first, and the page stays.
    rig.open(MenuTarget::View(DashboardView::Ask));
    dashboard::update_feed(dashboard::FIELD_VOICE, b"asking");
    rig.rest(100);
    dashboard::update_feed(dashboard::FIELD_LAST_ANSWER, b"About 384,000 km.");
    dashboard::update_feed(dashboard::FIELD_VOICE, b"answered");
    rig.rest(100);
    assert_eq!((rig.hold(), rig.at().2), (Target::NewTopic, View::Ask));
    assert_eq!((rig.hold(), rig.at()), (Target::FirstScreen, HOME));

    // The driving screen lies over the first one; only from that does the display go off.
    dashboard::update_feed(dashboard::FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1fd");
    rig.rest(500);
    assert!(rig.apps.dashboard().drives());
    assert_eq!((rig.hold(), rig.at()), (Target::FirstScreen, HOME));
    assert!(!rig.apps.dashboard().drives());
    assert_eq!((rig.hold(), rig.at().0), (Target::Sleep, PowerState::Off));
}
