//! The Navigation app's pages as the wearer sees them, drawn by the simulator.

use io_local_app_dashboard as dashboard;
use io_local_app_sdk::{AppId, DashboardAction, DashboardActionKind};
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_shell::{ShellInput, ShellOutbound};
use io_local_ui::{RenderBackend, StereoPainter};

fn font() -> SoftBackend {
    let font = std::env::var("IO_LOCAL_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSans-Regular.ttf".into());
    SoftBackend::with_font_path(Some(std::path::Path::new(&font))).unwrap_or_else(|_| SoftBackend::without_font())
}

/// The picture of one arrow.
fn arrow(backend: &mut SoftBackend, word: &str, exact: &str, swept: f32) -> Vec<u8> {
    backend.clear(0);
    dashboard::turns::draw_turn(&mut StereoPainter::new(backend), 100.0, 100.0, 1.25, word, exact, swept);
    backend.pixels().to_vec()
}

#[test]
fn every_turn_has_an_arrow_of_its_own_within_its_place() {
    let mut backend = font();
    let codes = ["s", "tl", "tr", "bl", "br", "hl", "hr", "ul", "ur", "kl", "kr", "xl", "xr", "ml", "mr", "a", "o00", "o12", "o21", "o31", "o36"];
    let all: Vec<Vec<u8>> = codes.iter().map(|code| arrow(&mut backend, "", code, 1.0)).collect();
    for (at, picture) in all.iter().enumerate() {
        let lit: Vec<(usize, usize)> = (0..picture.len()).filter(|at| picture[*at] > 0).map(|at| (at % 540, at / 540)).collect();
        assert!((60..700).contains(&lit.len()), "{}: {} pixels", codes[at], lit.len());
        assert!(lit.iter().all(|(x, y)| (78..=122).contains(x) && (78..=122).contains(y)), "{} is too large", codes[at]);
        assert!(all[..at].iter().all(|other| other != picture), "{} looks like another", codes[at]);
    }
    // The words alone, from an older Lens; and letters no glasses know yet.
    for (word, code) in [("left", "tl"), ("right", "tr"), ("uturn", "ul"), ("roundabout", "o00"), ("arrive", "a"), ("straight", "s"), ("", "zz9999")] {
        assert!(arrow(&mut backend, word, "", 1.0) == arrow(&mut backend, "", code, 1.0), "{word}");
    }
    for bad in ["o", "ozz", "o9\u{e9}", "t"] {
        arrow(&mut backend, "", bad, 1.0);
    }
    // A new turn lights up from its start.
    let bright = |picture: &[u8]| picture.iter().filter(|at| **at == 255).count();
    assert!(bright(&arrow(&mut backend, "", "tl", 0.4)) < bright(&all[1]));
}

/// The Navigation page on the glasses, opened from the app menu.
struct Glasses {
    shell: io_local_shell::IoLocalShell,
    apps: io_local_desktop_sim::IoLocalAppSet,
    /// What the phone sent is one for the process.
    _alone: std::sync::MutexGuard<'static, ()>,
}

static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Glasses {
    fn on_the_map() -> Self {
        let alone = ALONE.lock().unwrap_or_else(|failed| failed.into_inner());
        dashboard::reset();
        let mut apps = io_local_desktop_sim::IoLocalAppSet::new();
        apps.nav = io_local_app_nav::NavApp::new_standby();
        let mut shell = io_local_shell::IoLocalShell::new_active(&mut apps);
        shell.system_mut().ble_connected = true;
        shell.set_home(AppId::Dashboard, &mut apps);
        let mut glasses = Self { shell, apps, _alone: alone };
        glasses.shell.open_menu(&mut glasses.apps);
        glasses.wait(1.0);
        assert!(glasses.apps.hub.focus(io_local_app_hub::MenuTarget::App(AppId::Nav)));
        glasses.press();
        glasses
    }
    fn wait(&mut self, seconds: f32) {
        for _ in 0..(seconds * 20.0) as u32 {
            self.shell.tick(0.05, &mut self.apps);
        }
    }
    fn press(&mut self) {
        self.shell.handle_input(ShellInput::CrownShortPress, &mut self.apps);
        self.wait(1.0);
    }
    fn choose(&mut self, row: &str) {
        self.press();
        let at = self.apps.nav.menu_rows().iter().position(|words| *words == row).expect("the row");
        for _ in 0..at {
            self.shell.handle_input(ShellInput::CrownRotate(1), &mut self.apps);
        }
        self.press();
    }
    /// What the phone was told of the map since the last time: `index`, `arg`.
    fn told(&mut self) -> Vec<(u8, u8)> {
        let mut told = Vec::new();
        while let Some(out) = self.shell.pop_outbound() {
            if let ShellOutbound::SendDashboardAction(DashboardAction { kind: DashboardActionKind::Map, index, arg, .. }) = out {
                told.push((index, arg));
            }
        }
        told
    }
}

#[test]
fn the_phone_is_told_what_the_page_shows_and_a_press_leads_home() {
    let mut glasses = Glasses::on_the_map();
    assert_eq!(glasses.told(), [(1, 1)]);
    dashboard::update_feed(dashboard::FIELD_NAV, b"d42 mph\x1f\x1f\x1f\x1f\x1fmap");
    glasses.choose("Speed and bends");
    assert_eq!(glasses.told(), [(2, 1)], "at once, and once");
    glasses.wait(21.0);
    assert_eq!(glasses.told(), [(2, 1)], "and again later");
    dashboard::update_feed(dashboard::FIELD_NAV, b"w\x1f\x1f\x1f\x1f\x1fmap");
    glasses.wait(1.0);
    assert_eq!(glasses.told(), [(1, 1)], "on foot it is the map");
    glasses.choose("Dashboard");
    assert_eq!(glasses.shell.active_app(), AppId::Dashboard);
    assert_eq!(glasses.told(), [(0, 0)]);
}

#[test]
fn a_place_is_asked_for_by_voice_and_picked_from_a_list() {
    use dashboard::{FIELD_NAV, FIELD_NAV_NEAR, FIELD_VOICE, update_feed};
    let mut glasses = Glasses::on_the_map();
    let sent = |glasses: &mut Glasses| {
        let mut sent = Vec::new();
        while let Some(out) = glasses.shell.pop_outbound() {
            match out {
                ShellOutbound::SendDashboardAction(did) if did.kind != DashboardActionKind::Refresh && (did.kind, did.arg) != (DashboardActionKind::Map, 1) => sent.push((did.kind, did.index, did.arg)),
                _ => {}
            }
        }
        sent
    };
    update_feed(FIELD_NAV, b"w\x1fMain St\x1f\x1f\x1f\x1fmap");
    update_feed(FIELD_NAV_NEAR, b"tea\x1f0.1 mi Old");
    glasses.choose("Find a place");
    assert_eq!(sent(&mut glasses), [(DashboardActionKind::Listen, 0, dashboard::LISTEN_PLACE)]);
    assert_eq!(dashboard::board().nav_near(), "", "what was found before is gone");
    update_feed(FIELD_VOICE, b"listening");
    glasses.press();
    assert_eq!(sent(&mut glasses), [(DashboardActionKind::StopListening, 0, 0)]);
    update_feed(FIELD_VOICE, b"thinking");
    glasses.wait(0.5);
    update_feed(FIELD_NAV_NEAR, b"coffee\x1f0.1 mi One\x1f0.4 mi Two\x1f2.0 mi Three");
    update_feed(FIELD_VOICE, b"idle");
    glasses.wait(0.5);
    for _ in 0..2 {
        glasses.shell.handle_input(ShellInput::CrownRotate(1), &mut glasses.apps);
    }
    glasses.press();
    assert_eq!(sent(&mut glasses), [(DashboardActionKind::Map, 2, 5)]);
    // The last row leads back, and starts nothing.
    glasses.choose("Find a place");
    update_feed(FIELD_NAV_NEAR, b"coffee\x1f0.1 mi One");
    glasses.shell.handle_input(ShellInput::CrownRotate(4), &mut glasses.apps);
    glasses.press();
    assert_eq!(sent(&mut glasses), [(DashboardActionKind::Listen, 0, dashboard::LISTEN_PLACE)]);
    // Called off while the phone writes it down.
    glasses.choose("Find a place");
    update_feed(FIELD_VOICE, b"thinking");
    glasses.wait(0.2);
    glasses.press();
    assert_eq!(sent(&mut glasses), [(DashboardActionKind::Listen, 0, dashboard::LISTEN_PLACE), (DashboardActionKind::DiscardDraft, 0, 0)]);
}

#[test]
fn from_a_route_the_menu_leads_to_the_dashboard_and_the_route_goes_on() {
    let mut glasses = Glasses::on_the_map();
    dashboard::update_feed(dashboard::FIELD_NAV, b"670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1fd42 mph\x1f\x1ftl");
    glasses.choose("Dashboard");
    assert_eq!(glasses.shell.active_app(), AppId::Dashboard);
    assert!(!glasses.apps.dashboard().drives() && !dashboard::board().nav().is_empty());
}

/// What the phone says: the speed or `w`, with a route or without one.
fn says(travel: &str, route: bool) {
    let words = if route { format!("670 ft\x1fTurn left\x1f2.7 mi\x1f\x1fto Costco\x1fleft\x1f\x1f{travel}\x1f\x1ftl") } else { format!("{travel}\x1fMain St\x1f\x1f\x1f\x1fmap") };
    dashboard::update_feed(dashboard::FIELD_NAV, words.as_bytes());
}

impl Glasses {
    fn lit(&self) -> bool {
        self.shell.power_state() == io_local_shell::PowerState::Active
    }
}

#[test]
fn with_no_route_the_display_goes_dark_as_on_any_page() {
    for travel in ["w", "d0 mph", "d42 mph", "d-- mph"] {
        let mut glasses = Glasses::on_the_map();
        says(travel, false);
        glasses.wait(25.0);
        assert!(glasses.lit(), "{travel}");
        glasses.wait(8.0);
        assert!(!glasses.lit(), "{travel}: the map");
    }
    // The speed, in a car that stands or whose speed is not known.
    for travel in ["d0 mph", "d-- mph"] {
        let mut glasses = Glasses::on_the_map();
        says(travel, false);
        glasses.choose("Speed and bends");
        glasses.wait(35.0);
        assert!(!glasses.lit(), "{travel}: the speed");
    }
}

#[test]
fn the_speed_stays_lit_while_the_car_moves_and_goes_dark_when_it_stands() {
    let mut glasses = Glasses::on_the_map();
    says("d42 mph", false);
    glasses.choose("Speed and bends");
    glasses.wait(200.0);
    assert!(glasses.lit(), "on the way");
    says("d0 mph", false);
    glasses.wait(25.0);
    assert!(glasses.lit(), "a red light");
    glasses.wait(8.0);
    assert!(!glasses.lit(), "with no route it is as any page");
    drop(glasses);

    let mut glasses = Glasses::on_the_map();
    says("d42 mph", true);
    glasses.choose("Speed and bends");
    glasses.wait(200.0);
    says("d0 mph", true);
    glasses.wait(110.0);
    assert!(glasses.lit(), "a long red light on a route");
    says("d7 mph", true);
    glasses.wait(1.0);
    says("d0 mph", true);
    glasses.wait(115.0);
    assert!(glasses.lit(), "counted again from the last movement");
    glasses.wait(8.0);
    assert!(!glasses.lit(), "two minutes");
    says("d42 mph", true);
    glasses.wait(5.0);
    assert!(!glasses.lit(), "what the phone says does not light it");
}

#[test]
fn a_route_keeps_the_map_lit_until_it_ends_or_the_phone_goes() {
    let ends: [(&str, fn(&mut Glasses)); 3] = [
        ("over", |_| dashboard::update_feed(dashboard::FIELD_NAV, b"")),
        ("arrived", |_| dashboard::update_feed(dashboard::FIELD_NAV, b"\x1fArrived\x1f\x1f\x1fto Costco\x1farrive\x1f\x1fw")),
        ("away", |glasses| {
            glasses.shell.system_mut().ble_connected = false;
            dashboard::link_lost();
        }),
    ];
    for (what, end) in ends {
        let mut glasses = Glasses::on_the_map();
        says("w", true);
        glasses.wait(200.0);
        assert!(glasses.lit(), "on the way");
        end(&mut glasses);
        glasses.wait(35.0);
        assert!(!glasses.lit(), "{what}");
    }
}

#[test]
fn folded_glasses_are_dark_whatever_shows() {
    use dashboard::{FIELD_VOICE, update_feed};
    let shows: [(&str, fn(&mut Glasses)); 3] = [
        ("a route on the map", |_| says("w", true)),
        ("the speed on the way", |glasses| {
            says("d42 mph", true);
            glasses.choose("Speed and bends");
        }),
        ("listening", |glasses| {
            glasses.choose("Find a place");
            update_feed(FIELD_VOICE, b"listening");
        }),
    ];
    for (what, show) in shows {
        let mut glasses = Glasses::on_the_map();
        show(&mut glasses);
        glasses.wait(40.0);
        assert!(glasses.lit() && glasses.apps.nav.stays_awake(), "{what}");
        glasses.shell.handle_input(ShellInput::TempleFolded(true), &mut glasses.apps);
        assert!(!glasses.lit() && !glasses.shell.should_power_display(), "{what}");
        says("d43 mph", true);
        glasses.wait(5.0);
        assert!(!glasses.lit() && !glasses.shell.should_power_display(), "{what}, and more from the phone");
    }
}

#[test]
fn a_banner_over_the_map_takes_the_crown_and_the_map_keeps_its_size() {
    use io_local_bt::ancs::{PhoneAlert, PhoneNotification};
    use io_local_protocol::notify::NotifyMessage;
    let mut glasses = Glasses::on_the_map();
    dashboard::update(dashboard::FIELD_NAV_ROAD, 0, 1, 1, b"220148080e650");
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"8074007f");
    dashboard::update_feed(dashboard::FIELD_NAV, b"w\x1fMain St\x1f\x1f\x1f\x1fmap");
    let turn = |glasses: &mut Glasses| {
        glasses.shell.handle_input(ShellInput::CrownTurnBegins, &mut glasses.apps);
        glasses.shell.handle_input(ShellInput::CrownRotate(1), &mut glasses.apps);
    };
    let picture = |glasses: &mut Glasses| {
        glasses.wait(2.0);
        let mut backend = SoftBackend::without_font();
        io_local_desktop_sim::scenes::render_mono(&mut glasses.shell, &mut glasses.apps, &mut backend);
        backend.pixels().to_vec()
    };
    let before = picture(&mut glasses);
    // The box for "Hey Claude": it only stays longer.
    let said = dashboard::update_for_banner(dashboard::FIELD_LIVE, 0, 1, 1, "\u{1f}w\u{1f}\u{1f}Listening...".as_bytes()).expect("the box");
    glasses.shell.on_notify_message(NotifyMessage::Toast(io_local_shell::own_card_toast(said.title, &said.words, said.ms)));
    glasses.wait(0.5);
    turn(&mut glasses);
    assert!(glasses.shell.toast().is_presenting());
    glasses.shell.handle_input(ShellInput::CrownShortPress, &mut glasses.apps);
    assert_eq!(glasses.shell.active_app(), AppId::Nav);
    assert!(!glasses.shell.toast().is_presenting());
    assert!(picture(&mut glasses) == before, "the map was zoomed under the box");
    // With no banner the same turn is the map's.
    turn(&mut glasses);
    assert!(picture(&mut glasses) != before);
    // A message: opened, and the map is left.
    dashboard::update(dashboard::FIELD_NOTIFY_APP, 0, 1, 1, "com.apple.MobileSMS\u{1f}Messages".as_bytes());
    let one = PhoneNotification { uid: 1, category: 4, app: "com.apple.MobileSMS".try_into().unwrap(), title: "Sam".try_into().unwrap(), message: "Coming?".try_into().unwrap(), ..Default::default() };
    glasses.shell.on_notify_message(dashboard::phone_alert(&PhoneAlert::New(one)).unwrap());
    glasses.wait(0.5);
    turn(&mut glasses);
    assert_eq!((glasses.shell.active_app(), glasses.apps.dashboard().view()), (AppId::Dashboard, dashboard::View::Notice));
}
