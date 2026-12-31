//! The crown on the banner of a phone notification.
//!
//! One test in its own process: the dashboard's board is one for the whole program.

use io_local_app_dashboard::{self as dashboard, View};
use io_local_app_sdk::AppId;
use io_local_bt::ancs::{PhoneAlert, PhoneNotification};
use io_local_desktop_sim::IoLocalAppSet;
use io_local_shell::{IoLocalShell, PowerState, ShellInput};

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
}

impl Rig {
    fn input(&mut self, input: ShellInput) {
        self.shell.handle_input(input, &mut self.apps);
    }
    fn rest(&mut self, ms: u32) {
        for _ in 0..ms / 20 {
            self.shell.tick(0.02, &mut self.apps);
        }
    }
}

/// A turn begun on a phone notification's banner opens it; a press still only puts it away; and the
/// crown is left alone while it was turning already.
#[test]
fn a_turn_begun_on_a_banner_opens_that_notification() {
    let banner = |rig: &mut Rig, uid: u32| {
        dashboard::update(dashboard::FIELD_NOTIFY_APP, 0, 1, 1, "com.apple.MobileSMS\u{1f}Messages".as_bytes());
        let one = PhoneNotification { uid, category: 4, app: "com.apple.MobileSMS".try_into().unwrap(), title: "Sam".try_into().unwrap(), message: format!("Coming, {uid}?").as_str().try_into().unwrap(), ..Default::default() };
        rig.shell.on_notify_message(dashboard::phone_alert(&PhoneAlert::New(one)).unwrap());
        rig.rest(300);
        assert!(rig.shell.toast().is_presenting());
    };
    dashboard::reset();
    let mut apps = IoLocalAppSet::new();
    let mut shell = IoLocalShell::new_active(&mut apps);
    shell.system_mut().ble_connected = true;
    shell.set_home(AppId::Dashboard, &mut apps);
    let mut rig = Rig { shell, apps };
    rig.rest(1_500);
    banner(&mut rig, 1);
    // Turning already when it came: that goes on where it was.
    rig.input(ShellInput::CrownRotate(1));
    assert!(rig.shell.toast().is_presenting());
    assert_ne!(rig.apps.dashboard().view(), View::Notice);
    rig.input(ShellInput::CrownTurnBegins);
    rig.input(ShellInput::CrownRotate(-1));
    assert!(rig.shell.toast().is_presenting(), "up is not down");
    rig.input(ShellInput::CrownTurnBegins);
    rig.input(ShellInput::CrownRotate(1));
    assert!(!rig.shell.toast().is_presenting());
    assert_eq!((rig.shell.active_app(), rig.apps.dashboard().view()), (AppId::Dashboard, View::Notice));
    rig.rest(500);
    banner(&mut rig, 2);
    rig.input(ShellInput::CrownShortPress);
    assert!(!rig.shell.toast().is_presenting());
    // On a dark display the turn lights it, on that notification.
    rig.shell.sleep_immediate();
    banner(&mut rig, 3);
    assert_eq!(rig.shell.power_state(), PowerState::Off);
    rig.input(ShellInput::CrownTurnBegins);
    rig.input(ShellInput::CrownRotate(1));
    rig.rest(500);
    assert_eq!((rig.shell.power_state(), rig.shell.active_app(), rig.apps.dashboard().view()), (PowerState::Active, AppId::Dashboard, View::Notice));
}
