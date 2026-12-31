//! Two taps on the temple while the dashboard is in front mark the moment, and change nothing else.
//!
//! One test in its own process: the dashboard's board is one for the whole program.

use io_local_app_dashboard::{self as dashboard, View};
use io_local_app_sdk::AppId;
use io_local_desktop_sim::{IoLocalAppSet, SoftBackend, render_mono};
use io_local_protocol::system::{ClockSync, PhoneState, SystemMessage};
use io_local_shell::mark::Mark;
use io_local_shell::{IoLocalShell, PowerState, ShellInput, ShellOutbound};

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
        shell.set_home(AppId::Dashboard, &mut apps);
        let mut rig = Self { shell, apps, out: Vec::new(), ms: 10_000 };
        rig.clock(14, 31, 50);
        rig.rest(5_000);
        rig.out.clear();
        rig
    }
    fn clock(&mut self, hour: u8, minute: u8, second: u8) {
        self.shell.on_system_message(
            SystemMessage::ClockSync(ClockSync { year: 2026, month: 12, day: 29, weekday: 2, hour, minute, second }),
            &mut self.apps,
        );
    }
    fn phone_comes(&mut self) {
        self.shell.on_system_message(
            SystemMessage::PhoneState(PhoneState { battery_pct: 80, charging: false, screen_on: false, rssi_dbm: 0 }),
            &mut self.apps,
        );
        self.out.extend(self.shell.drain_outbound());
    }
    fn input(&mut self, input: ShellInput) {
        self.shell.set_now_ms(self.ms);
        self.shell.handle_input(input, &mut self.apps);
        self.out.extend(self.shell.drain_outbound());
    }
    fn rest(&mut self, ms: u32) {
        for _ in 0..ms / 10 {
            self.ms += 10;
            self.shell.set_now_ms(self.ms);
            self.shell.tick(0.01, &mut self.apps);
            self.out.extend(self.shell.drain_outbound());
            // What moves on the page comes to rest only by being drawn.
            if self.ms % 200 == 0 && self.shell.needs_render(&self.apps) {
                render_mono(&mut self.shell, &mut self.apps, &mut SoftBackend::without_font());
            }
        }
    }
    fn two_taps(&mut self) {
        self.input(ShellInput::TempleTap);
        self.rest(250);
        self.input(ShellInput::TempleTapAgain);
        self.rest(700);
    }
    fn says(&self) -> Option<&str> {
        self.shell.toast().is_visible().then(|| self.shell.toast().active_toast().unwrap().preview.as_str())
    }
    fn sent(&mut self) -> Vec<Mark> {
        let sent = self.out.iter().filter_map(|out| if let ShellOutbound::SendMark(mark) = out { Some(*mark) } else { None }).collect();
        self.out.clear();
        sent
    }
}

#[test]
fn two_taps_on_the_dashboard_mark_the_moment() {
    // With the display on: said, saved and sent, and the page is as it was.
    let mut rig = Rig::new();
    rig.rest(5_000);
    rig.two_taps();
    assert_eq!(rig.says(), Some("Marked 14:32"));
    assert!(rig.out.contains(&ShellOutbound::SaveMarks));
    let first = rig.sent();
    assert_eq!((first.len(), first[0].age_s), (1, Some(0)));
    assert_eq!((rig.shell.power_state(), rig.shell.active_app(), rig.apps.dashboard().view()), (PowerState::Active, AppId::Dashboard, View::Glance));
    rig.rest(2_600);
    assert_eq!(rig.says(), None, "two seconds and no more");
    // The mark does not keep the display on: it goes off thirty seconds after it was last touched
    // (nothing has been since the start), not after the taps.
    rig.rest(30_000 - 5_000 - 5_000 - 950 - 2_600 + 400);
    assert_eq!(rig.shell.power_state(), PowerState::Off);

    // The phone has it; it is not sent again.
    rig.shell.mark_taken(first[0].at);
    assert!(rig.shell.marks().is_empty());
    rig.phone_comes();
    assert_eq!(rig.sent(), []);

    // With the display off: the first tap wakes it as ever, and after the two seconds it is dark.
    rig.rest(2_000);
    assert!(!rig.shell.should_power_display());
    let began = rig.ms;
    rig.input(ShellInput::TempleTap);
    assert_eq!(rig.shell.power_state(), PowerState::Active);
    rig.rest(300);
    rig.input(ShellInput::TempleTapAgain);
    assert!(rig.shell.recommended_sleep_ms() <= 600, "the loop looks again in time");
    rig.rest(700);
    assert!(rig.says().is_some_and(|says| says.starts_with("Marked 14:32")));
    assert_eq!(rig.shell.power_state(), PowerState::Off);
    while rig.shell.should_power_display() {
        rig.rest(10);
        assert!(rig.ms - began < 3_600, "the display stays on");
    }
    // One tap wakes it and leaves it on.
    rig.sent();
    rig.rest(3_000);
    rig.input(ShellInput::TempleTap);
    rig.rest(3_000);
    assert_eq!(rig.shell.power_state(), PowerState::Active);
    assert_eq!(rig.says(), None);
    assert_eq!(rig.sent(), []);

    // With the phone away: kept in order, sent one at a time when it is back.
    let mut rig = Rig::new();
    rig.two_taps();
    rig.rest(60_000);
    rig.input(ShellInput::TempleTap);
    rig.rest(3_000);
    rig.two_taps();
    rig.rest(120_000);
    assert_eq!(rig.shell.marks().len(), 2);
    rig.sent();
    rig.phone_comes();
    let one = rig.sent();
    assert_eq!(one.len(), 1);
    assert!((184..=186).contains(&one[0].age_s.unwrap()), "{one:?}");
    rig.shell.mark_taken(one[0].at);
    rig.rest(10);
    let two = rig.sent();
    assert_eq!(two.len(), 1);
    assert!((120..=122).contains(&two[0].age_s.unwrap()), "{two:?}");
    assert_eq!(rig.shell.marks().len(), 1);

    // No room: it says so, and nothing is lost.
    let mut rig = Rig::new();
    for n in 1..=16usize {
        rig.two_taps();
        assert_eq!(rig.says().unwrap().starts_with("Marked"), n <= 15);
        rig.rest(3_000);
    }
    assert_eq!(rig.shell.marks().len(), 15);

    // Everywhere else each tap is what it was, and nothing is marked.
    let mut rig = Rig::new();
    rig.shell.open_settings(&mut rig.apps);
    rig.rest(2_000);
    rig.two_taps();
    assert!(rig.shell.marks().is_empty());
    // From the menu, the first of the two opens the dashboard.
    let mut rig = Rig::new();
    rig.shell.open_menu(&mut rig.apps);
    rig.rest(2_000);
    rig.two_taps();
    assert_eq!((rig.shell.active_app(), rig.shell.marks().len()), (AppId::Dashboard, 0));
    // While the phone listens for a question or translates.
    for voice in ["listening", "thinking", "translating"] {
        let mut rig = Rig::new();
        dashboard::update_feed(dashboard::FIELD_VOICE, voice.as_bytes());
        rig.two_taps();
        assert!(rig.shell.marks().is_empty(), "{voice}");
    }

    // The jolts of a turned or pressed crown, and of the glasses being opened and put on.
    let mut rig = Rig::new();
    rig.input(ShellInput::CrownRotate(1));
    rig.rest(300);
    rig.two_taps();
    rig.rest(1_500);
    rig.input(ShellInput::TempleFolded(true));
    rig.rest(500);
    rig.two_taps();
    rig.input(ShellInput::TempleFolded(false));
    rig.rest(500);
    rig.two_taps();
    assert!(rig.shell.marks().is_empty());

    // The two taps that put an alarm off mark nothing.
    let mut rig = Rig::new();
    rig.shell.set_alarms(Some(io_local_app_sdk::alarms::Ringing { place: 0, minute: 872 }), None, None);
    rig.rest(2_000);
    assert!(rig.shell.alarm_is_up());
    rig.two_taps();
    assert!(!rig.shell.alarm_is_up() && rig.shell.marks().is_empty());

    // The host keeps the time and does not know it yet: marked all the same, and put right by it.
    let mut rig = Rig::new();
    rig.shell = IoLocalShell::new_active(&mut rig.apps);
    rig.shell.set_now_ms(rig.ms);
    rig.shell.set_home(AppId::Dashboard, &mut rig.apps);
    rig.shell.set_clock(None, 0);
    rig.rest(5_000);
    rig.two_taps();
    assert_eq!(rig.says(), Some("Marked"));
    rig.rest(10_000);
    rig.out.clear();
    let time = ClockSync { year: 2026, month: 12, day: 29, weekday: 2, hour: 14, minute: 40, second: 0 };
    rig.shell.set_clock(Some(time), 0);
    rig.phone_comes();
    assert!(rig.out.contains(&ShellOutbound::SaveMarks));
    let one = rig.sent();
    assert_eq!((one.len(), one[0].age_s), (1, Some(10)));
    assert_eq!(one[0].at, io_local_shell::mark::clock_seconds(rig.shell.system()) - 10);
}
