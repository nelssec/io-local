//! A press acts at once, on every screen the wearer can be on; it waits for a second one only in
//! Settings, where two lead home and what the first would do cannot be taken back. In the app menu
//! and in Settings the first of two is taken back. Everywhere else the second is a press like the
//! first, or nothing where one of them would last. Two presses open nothing of their own.
//!
//! One test in its own process: the dashboard's board is one for the whole program.

use io_local_app_dashboard::{self as dashboard, View};
use io_local_app_hub::MenuTarget;
use io_local_app_sdk::{AppId, DashboardActionKind as Kind, DashboardView, OWN_TOAST_ID};
use io_local_app_settings::SettingRow;
use io_local_desktop_sim::{IoLocalAppSet, SoftBackend, render_mono};
use io_local_protocol::AppPayload;
use io_local_protocol::hosted::{HostedApp, HostedMessage, HostedReply};
use io_local_protocol::notify::{NotificationToast, NotifyAppKind, NotifyMessage};
use io_local_shell::{IoLocalShell, PowerState, ShellInput, ShellOutbound};
use io_local_ui::motion::MotionPolicy;

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    out: Vec<ShellOutbound>,
    ms: u32,
}

impl Rig {
    fn new() -> Self {
        dashboard::reset();
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        shell.set_now_ms(10_000);
        let sys = shell.system_mut();
        (sys.ble_connected, sys.hour, sys.minute) = (true, 9, 41);
        (sys.month, sys.day, sys.weekday) = (10, 14, 2);
        sys.agents = true;
        shell.set_home(AppId::Dashboard, &mut apps);
        for (index, todo) in ["Send the drawing\x1f", "Book flights\x1fFri", "Renew the permit\x1f"].iter().enumerate() {
            dashboard::update(dashboard::FIELD_TODO, index as u8, 3, 1, todo.as_bytes());
        }
        for (index, agent) in ["blocked\x1frelay", "working\x1ffirmware"].iter().enumerate() {
            dashboard::update(dashboard::FIELD_AGENT, index as u8, 2, 5, agent.as_bytes());
        }
        let mut rig = Self { shell, apps, out: Vec::new(), ms: 10_000 };
        rig.rest(1_500);
        rig
    }
    fn input(&mut self, input: ShellInput) {
        self.shell.set_now_ms(self.ms);
        self.shell.handle_input(input, &mut self.apps);
        self.out.extend(self.shell.drain_outbound());
    }
    fn rest(&mut self, ms: u32) {
        for _ in 0..ms / 20 {
            self.ms += 20;
            self.shell.set_now_ms(self.ms);
            self.shell.tick(0.02, &mut self.apps);
            self.out.extend(self.shell.drain_outbound());
        }
    }
    fn press(&mut self) {
        self.input(ShellInput::CrownShortPress);
        self.rest(1_000);
    }
    fn turn(&mut self, steps: i16) {
        self.input(ShellInput::CrownRotate(steps));
        self.rest(1_000);
    }
    fn menu(&mut self, target: MenuTarget) {
        self.shell.open_menu(&mut self.apps);
        self.rest(500);
        assert!(self.apps.hub.focus(target));
        self.rest(500);
    }
    fn open(&mut self, target: MenuTarget) {
        self.menu(target);
        self.press();
    }
    fn settings(&mut self, row: SettingRow) {
        self.shell.open_settings(&mut self.apps);
        self.apps.settings.select_row(row);
        self.rest(1_000);
    }
    /// Whether what a press does here cannot be taken back.
    fn stays(&self) -> bool {
        use io_local_app_sdk::AppRegistry;
        self.apps.press_stays(self.shell.active_app(), self.shell.system())
    }
    /// All that can be seen, and all that is not at rest.
    fn state(&mut self) -> (String, Vec<u8>) {
        let mut backend = SoftBackend::without_font();
        render_mono(&mut self.shell, &mut self.apps, &mut backend);
        let words = format!(
            "{:?} {:?} {:?} eyes={:?} {:?} dwell={} motion={} look={} crown={} memory={} todos={} unread={} editing={} rollback={} about={} hosted={:?}",
            self.shell.power_state(),
            self.shell.active_app(),
            self.apps.dashboard().view(),
            self.shell.system().eyes,
            self.shell.settings_sync(),
            self.shell.system().dwell_open,
            self.shell.system().motion_full,
            self.shell.system().look_around,
            self.shell.system().crown_level,
            self.shell.system().extra_memory,
            dashboard::board().todos().len(),
            dashboard::board().unread(),
            self.apps.settings.is_editing(),
            self.apps.settings.is_rollback_armed(),
            self.apps.settings.about_shows_ble(),
            self.apps.hosted.open_session(),
        );
        (words, backend.snapshot_l8())
    }
    /// What the phone was told to do, but for asking for its lists again and looking at an agent.
    fn told(&self) -> Vec<ShellOutbound> {
        let told = |event: &&ShellOutbound| match event {
            ShellOutbound::SendDashboardAction(action) => !matches!(action.kind, Kind::Refresh | Kind::AgentOpen),
            ShellOutbound::SendHosted(_) | ShellOutbound::RequestStockRollback | ShellOutbound::KeepEyes(_) => true,
            _ => false,
        };
        self.out.iter().filter(told).copied().collect()
    }
}

/// What two quick presses are.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Two {
    /// The way home; the first is taken back.
    Home,
    /// The same as one: the first lasts, or the second would, or the first only woke the display.
    One,
    /// Two presses.
    Both,
}

/// Every screen, by name: whether a first press there acts at once, what two are, and how to come
/// to it.
fn screens() -> Vec<(&'static str, bool, Two, fn(&mut Rig))> {
    let mut all: Vec<(&'static str, bool, Two, fn(&mut Rig))> = vec![
        ("home", true, Two::Both, |_| {}),
        ("home, a to-do chosen", true, Two::Both, |rig| {
            rig.input(ShellInput::CrownRotate(1));
            rig.rest(200);
        }),
        ("home, a to-do just ticked off", true, Two::Both, |rig| {
            rig.input(ShellInput::CrownRotate(1));
            rig.input(ShellInput::CrownShortPress);
            rig.rest(600);
        }),
        ("to-dos", true, Two::One, |rig| rig.open(MenuTarget::View(DashboardView::Todos))),
        ("live", true, Two::Both, |rig| rig.open(MenuTarget::View(DashboardView::Live))),
        ("agents", true, Two::One, |rig| rig.open(MenuTarget::View(DashboardView::Agents))),
        ("an agent, speak", true, Two::One, |rig| {
            rig.open(MenuTarget::View(DashboardView::Agents));
            rig.press();
        }),
        ("an agent, output", true, Two::Both, |rig| {
            rig.open(MenuTarget::View(DashboardView::Agents));
            rig.press();
            rig.turn(1);
        }),
        ("an agent's output", true, Two::One, |rig| {
            rig.open(MenuTarget::View(DashboardView::Agents));
            rig.press();
            rig.turn(1);
            rig.press();
            assert_eq!(rig.apps.dashboard().view(), View::Output);
        }),
        ("ask", true, Two::One, |rig| rig.open(MenuTarget::View(DashboardView::Ask))),
        ("translate", true, Two::One, |rig| rig.open(MenuTarget::View(DashboardView::Translate))),
        ("the day", true, Two::Both, |rig| rig.open(MenuTarget::View(DashboardView::Day))),
        ("navigation", true, Two::One, |rig| rig.open(MenuTarget::App(AppId::Nav))),
        ("apps", true, Two::One, |rig| {
            offer(rig);
            rig.open(MenuTarget::App(AppId::Hosted));
        }),
        ("menu on the dashboard", true, Two::Home, |rig| rig.menu(MenuTarget::App(AppId::Dashboard))),
        ("menu on to-dos", true, Two::Home, |rig| rig.menu(MenuTarget::View(DashboardView::Todos))),
        ("menu on ask", true, Two::Home, |rig| rig.menu(MenuTarget::View(DashboardView::Ask))),
        ("menu on navigation", true, Two::Home, |rig| rig.menu(MenuTarget::App(AppId::Nav))),
        ("menu on apps", true, Two::Home, |rig| rig.menu(MenuTarget::App(AppId::Hosted))),
        ("menu on settings", true, Two::Home, |rig| rig.menu(MenuTarget::App(AppId::Settings))),
        ("asleep", true, Two::One, |rig| {
            rig.shell.sleep(false);
            rig.rest(1_000);
        }),
        ("roll back's choices open", false, Two::Home, |rig| {
            rig.settings(SettingRow::StockRollback);
            rig.press();
            assert!(rig.apps.settings.is_rollback_armed());
        }),
        ("roll back chosen", false, Two::Home, |rig| {
            rig.settings(SettingRow::StockRollback);
            rig.press();
            rig.turn(1);
            assert!(rig.apps.settings.is_rollback_chosen());
        }),
        // Two leave without saving; what was tried is put back.
        ("eye fit, the press that saves", false, Two::Home, |rig| {
            rig.settings(SettingRow::EyeFit);
            rig.press();
            rig.turn(2);
            rig.press();
            rig.press();
            assert!(rig.apps.settings.fitting().is_some() && rig.shell.system().eyes != Default::default());
        }),
    ];
    // The dashboard's own list, reached by turning past the to-dos.
    all.push(("the list on the dashboard, notices", true, Two::Both, |rig| {
        dashboard::notified("Messages", "Jo", "Running late", 570);
        rig.turn(1);
        rig.turn(1);
        rig.turn(1);
        rig.turn(1);
        while rig.apps.dashboard().view() == View::Menu {
            let mut look = rig.apps.clone();
            let mut cmds = Default::default();
            use io_local_app_sdk::{AppInput, AppRegistry};
            let unread = dashboard::board().unread();
            if !look.press_stays(AppId::Dashboard, rig.shell.system()) {
                look.on_input(AppId::Dashboard, AppInput::CrownPress, rig.shell.system(), &mut Default::default(), &mut cmds);
                let notices = look.dashboard().view() == View::Notices;
                look.undo_press(AppId::Dashboard);
                assert_eq!((look.dashboard().view(), dashboard::board().unread()), (View::Menu, unread));
                if notices {
                    return;
                }
            }
            rig.turn(1);
        }
        panic!("no notices in the list: {:?}", rig.apps.dashboard().view());
    }));
    all
}

fn offer(rig: &mut Rig) {
    let mut apps = heapless::Vec::new();
    let mut name = heapless::String::new();
    let _ = name.push_str("Tally");
    let _ = apps.push(HostedApp { id: 3, icon: 1, name });
    rig.shell.on_app_payload(&AppPayload::Hosted(HostedMessage::Catalog(apps)), &mut rig.apps);
}

/// What is to be seen, and what the phone was told.
type End = ((String, Vec<u8>), Vec<ShellOutbound>);

fn end(rig: &mut Rig) -> End {
    (rig.state(), rig.told())
}

fn same(name: &str, got: &End, wanted: &End) {
    assert_eq!(got.0.0, wanted.0.0, "{name}");
    assert!(got.0.1 == wanted.0.1, "{name}: the picture differs");
    assert_eq!(got.1, wanted.1, "{name}: what the phone was told");
}

#[test]
fn a_press_acts_at_once_and_two_open_nothing_of_their_own() {
    let mut names = screens();
    for row in SettingRow::ALL {
        // Held as a pair with its row, for the closure takes nothing with it.
        let name: &'static str = Box::leak(format!("settings, {row:?}").into_boxed_str());
        names.push((name, row != SettingRow::ExtraMemory, Two::Home, |_| {}));
    }
    for (name, at_once, two, come) in names {
        let row = SettingRow::ALL.into_iter().find(|row| name == format!("settings, {row:?}"));
        let start = || {
            let mut rig = Rig::new();
            come(&mut rig);
            if let Some(row) = row {
                rig.settings(row);
            }
            rig.out.clear();
            rig
        };

        // The second press comes 40, 200 and 340 ms after the first ended.
        for gap in [40, 200, 340] {
            let mut was = start();
            if two != Two::Home {
                was.input(ShellInput::CrownShortPress);
            }
            was.rest(gap);
            match two {
                Two::Home => was.input(ShellInput::CrownDoubleClick),
                Two::One => {}
                Two::Both => was.input(ShellInput::CrownShortPress),
            }
            was.rest(8_000);
            if two == Two::Home {
                assert_eq!(was.shell.active_app(), AppId::Dashboard, "{name}");
            }
            let wanted = end(&mut was);
            let mut now = start();
            now.input(ShellInput::CrownFirstPress);
            now.rest(gap);
            now.input(ShellInput::CrownDoubleClick);
            now.rest(8_000);
            same(&format!("{name}, double after {gap} ms"), &end(&mut now), &wanted);
        }

        // One press alone: what a whole press does, once, and at once where it can be.
        let mut before = start();
        let resting = before.state();
        let mut whole = start();
        whole.input(ShellInput::CrownShortPress);
        let whole_now = (whole.shell.active_app(), whole.shell.power_state(), whole.apps.dashboard().view(), whole.shell.settings_sync());
        whole.rest(1_000);
        let wanted = end(&mut whole);
        let mut single = start();
        single.input(ShellInput::CrownFirstPress);
        let single_now = (single.shell.active_app(), single.shell.power_state(), single.apps.dashboard().view(), single.shell.settings_sync());
        if at_once {
            assert_eq!(single_now, whole_now, "{name}: acts on the first event");
        } else {
            assert_eq!(single.told(), [], "{name}: waits");
            assert_eq!(single.state().0, resting.0, "{name}: waits");
        }
        single.rest(340);
        single.input(ShellInput::CrownPressSettled);
        single.rest(660);
        same(name, &end(&mut single), &wanted);

        // Pressed, then pressed and held: what holding alone does, or, where the press lasts, the
        // press and the hold. (Off, a hold does nothing; the press before it has put the display on.)
        if name == "asleep" {
            continue;
        }
        let lasts = at_once && start().stays();
        let hold = |first: Option<ShellInput>| {
            let mut rig = start();
            if let Some(first) = first {
                rig.input(first);
            }
            rig.rest(200);
            for _ in 0..60 {
                rig.input(ShellInput::CrownHoldProgress { holding: true, dt_s: 0.02 });
                rig.rest(20);
            }
            rig.input(ShellInput::CrownHoldProgress { holding: false, dt_s: 0.0 });
            rig.rest(8_000);
            end(&mut rig)
        };
        same(&format!("{name}, held"), &hold(Some(ShellInput::CrownFirstPress)), &hold(lasts.then_some(ShellInput::CrownShortPress)));
    }

    // The phone starts an app once, however quick a second press is. (What an open one is given:
    // `a_second_quick_press_a_long_press_and_a_shake_stay_with_the_glasses`.)
    let mut rig = Rig::new();
    offer(&mut rig);
    rig.open(MenuTarget::App(AppId::Hosted));
    rig.out.clear();
    rig.input(ShellInput::CrownFirstPress);
    let (session, _) = rig.apps.hosted.open_session().expect("opening");
    rig.rest(200);
    rig.input(ShellInput::CrownDoubleClick);
    rig.rest(1_000);
    let told = [ShellOutbound::SendHosted(HostedReply::Open { id: 3, session })];
    assert_eq!((rig.told().as_slice(), rig.shell.active_app()), (&told[..], AppId::Hosted));

    // Two on the dashboard at rest: the menu, and its item in the middle. That is the dashboard.
    let mut rig = Rig::new();
    let rested = rig.state();
    rig.input(ShellInput::CrownFirstPress);
    assert_eq!(rig.shell.active_app(), AppId::Hub);
    rig.rest(200);
    rig.input(ShellInput::CrownDoubleClick);
    rig.rest(2_000);
    assert_eq!(rig.shell.active_app(), AppId::Dashboard);
    assert!(rested == rig.state(), "nothing lies over it");

    // The jolt of the press, felt as a tap, does not press what the press has opened.
    let mut rig = Rig::new();
    rig.input(ShellInput::CrownFirstPress);
    rig.rest(60);
    rig.input(ShellInput::TempleTap);
    rig.rest(300);
    assert_eq!(rig.shell.active_app(), AppId::Hub);
    rig.input(ShellInput::CrownPressSettled);
    rig.input(ShellInput::TempleTap);
    assert_eq!(rig.shell.active_app(), AppId::Dashboard, "a real tap works as before");

    // A banner of the glasses' own is put away by the first press, and that does nothing else;
    // neither does a second one.
    let mut rig = Rig::new();
    let mut sender = heapless::String::new();
    let _ = sender.push_str("Timer done");
    rig.shell.on_notify_message(NotifyMessage::Toast(NotificationToast { id: OWN_TOAST_ID, app: NotifyAppKind::Calendar, ttl_ms: 9_000, sender, preview: heapless::String::new(), icon_16x16: None }));
    rig.rest(500);
    rig.input(ShellInput::CrownFirstPress);
    assert!(!rig.shell.toast().is_presenting());
    assert_eq!(rig.shell.active_app(), AppId::Dashboard);
    rig.rest(200);
    rig.input(ShellInput::CrownDoubleClick);
    rig.rest(1_000);
    assert_eq!((rig.shell.active_app(), rig.apps.dashboard().view()), (AppId::Dashboard, View::Glance));

    // Woken by a press, the first picture is whole: nothing grows or fades in.
    let mut rig = Rig::new();
    rig.shell.sleep(false);
    rig.rest(1_000);
    rig.input(ShellInput::CrownFirstPress);
    rig.rest(20);
    assert_eq!(rig.shell.power_state(), PowerState::Active);
    assert!(!rig.shell.transitions().is_active());
    let first = rig.state();
    rig.rest(2_000);
    assert!(first == rig.state(), "the first picture is the one that stays");

    // And with motion reduced an app is there at once.
    let mut rig = Rig::new();
    rig.shell.system_mut().motion_full = false;
    rig.rest(100);
    assert_eq!(rig.shell.system().motion, MotionPolicy::Reduced);
    rig.input(ShellInput::CrownFirstPress);
    rig.rest(20);
    assert_eq!(rig.shell.active_app(), AppId::Hub);
    assert!(!rig.shell.transitions().is_active());
}
