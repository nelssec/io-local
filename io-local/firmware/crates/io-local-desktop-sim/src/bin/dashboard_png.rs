//! Draw the dashboard's views with the simulator's software renderer, to look at the layout.
//!
//!     cargo run --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin dashboard_png -- \
//!         <out-dir> [--look <dir>] [--focus <dir>] [--map <dir>] [--font <file.ttf>]
//!
//! With only a directory it walks the pages as the wearer reaches them: home, the app menu, each
//! view the menu opens, and the list a turn of the crown brings up. `--focus` draws only the
//! resting dashboard, in each of its states, and `--look` adds the "Look around" frames after
//! the walk. `--map` draws the Navigation page with no route, and the notifications' list. The words are drawn with the TrueType font named by
//! `--font` or `IO_LOCAL_TEST_FONT`, else the first of [`FONTS`] that the glasses' own font
//! reader can open (it reads TrueType outlines, not the CFF ones in a `.ttc`), else with the
//! built-in bitmap letters.

use std::path::PathBuf;

use io_local_app_dashboard as dashboard;
use io_local_desktop_sim::IoLocalAppSet;
use io_local_desktop_sim::png_out::{WAVEGUIDE_H, WAVEGUIDE_W, write_waveguide_png};
use io_local_desktop_sim::scenes::render_mono;
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_shell::{IoLocalShell, ShellInput};

fn rows(field: u8, rev: u8, rows: &[&str]) {
    for (index, row) in rows.iter().enumerate() {
        dashboard::update(field, index as u8, rows.len() as u8, rev, row.as_bytes());
    }
}

/// Fonts looked for when none is named.
const FONTS: [&str; 3] = [
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
];

/// The value after `--name` on the command line.
fn flag(name: &str) -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == name {
            return args.next();
        }
    }
    None
}

fn backend_with_font() -> SoftBackend {
    let named = flag("--font").or_else(|| std::env::var("IO_LOCAL_TEST_FONT").ok());
    let tried: Vec<String> = named.into_iter().chain(FONTS.iter().map(|path| path.to_string())).collect();
    for path in &tried {
        match SoftBackend::with_font_path(Some(std::path::Path::new(path))) {
            Ok(backend) => {
                eprintln!("font: {path}");
                return backend;
            }
            Err(why) => eprintln!("font not used: {why}"),
        }
    }
    eprintln!("font: none found, the built-in bitmap letters are used");
    SoftBackend::without_font()
}

fn draw(name: &str, out: &std::path::Path, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, backend: &mut SoftBackend) {
    render_mono(shell, apps, backend);
    let path = out.join(format!("{name}.png"));
    write_waveguide_png(&path, backend.pixels(), WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
    println!("{}", path.display());
}

/// The resting dashboard in each of its states.
fn focus(out: &std::path::Path, backend: &mut SoftBackend) {
    use ShellInput::{CrownRotate, CrownShortPress as CrownPress};
    std::fs::create_dir_all(out).unwrap();
    const TODOS: [&str; 4] = [
        "Send the revised drawing to Priya\x1f",
        "Book flights for the 3rd\x1fFri",
        "Renew the parking permit\x1f",
        "Order printer paper\x1f",
    ];
    // A day with three meetings left on it, a little weather, a reminder and three to-dos.
    let day = |hour: u8, minute: u8| {
        dashboard::reset();
        dashboard::uptime(0);
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        let sys = shell.system_mut();
        (sys.ble_connected, sys.hour, sys.minute) = (true, hour, minute);
        (sys.month, sys.day, sys.weekday) = (10, 14, 2);
        (sys.battery_left_pct, sys.battery_right_pct) = (82, 80);
        dashboard::update_feed(dashboard::FIELD_WEATHER, "54\u{b0}F Partly Cloudy \u{b7} H 60\u{b0} L 47\u{b0}".as_bytes());
        dashboard::update_feed(dashboard::FIELD_AGENDA, b"540 570 - Stand-up\n690 750 - Design review\n840 900 - Supplier call\n990 1020 - Walk-through");
        dashboard::update_feed(dashboard::FIELD_MODE, b"LISTENING 2h");
        dashboard::update_feed(dashboard::FIELD_NEXT_REMINDER, "Next: Call the dentist \u{b7} Tue, 1:00 PM".as_bytes());
        rows(dashboard::FIELD_TODO, 1, &TODOS[..3]);
        // As on the glasses: the dashboard is home.
        shell.set_home(io_local_app_sdk::AppId::Dashboard, &mut apps);
        (shell, apps)
    };
    let run = |frames: usize, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        for _ in 0..frames {
            shell.tick(1.0 / 60.0, apps);
        }
    };
    let mut after = |frames: usize, name: &str, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        run(frames, shell, apps);
        draw(name, out, shell, apps, backend);
    };

    let (mut shell, mut apps) = day(9, 41);
    after(90, "01_morning", &mut shell, &mut apps);

    // The same, two hours after the phone last could say that it is so.
    let (mut shell, mut apps) = day(9, 41);
    dashboard::uptime(2 * 3_600_000);
    after(90, "01a_morning_old", &mut shell, &mut apps);

    // Eight minutes to a meeting, a reminder that is late, and three things going on.
    let (mut shell, mut apps) = day(11, 22);
    dashboard::update_feed(dashboard::FIELD_NEXT_REMINDER, "Next: Call the dentist \u{b7} Tue, 11:02 AM".as_bytes());
    rows(dashboard::FIELD_TODO, 2, &TODOS);
    dashboard::update_feed(dashboard::FIELD_AGENTS, b"Needs you: Atlas - 2 working");
    dashboard::update_feed(dashboard::FIELD_TIMERS, b"40920\x1f41192 Tea");
    dashboard::clock(11, 22);
    dashboard::notified_now("Messages", "Priya", "Running five minutes late");
    after(90, "02_meeting_in_8_min", &mut shell, &mut apps);
    // The same with only the agents and the weather old, by what the phone says of them.
    dashboard::update_feed(dashboard::FIELD_FRESH, b"130 2 2 20 5");
    after(30, "02a_meeting_agents_and_weather_old", &mut shell, &mut apps);

    // The next alarm, one nobody answered, one that rings; and before the phone has told the time.
    let (mut shell, mut apps) = day(9, 41);
    shell.set_alarms(None, Some(12 * 60 + 45), Some(420));
    after(90, "20_alarm_missed", &mut shell, &mut apps);
    shell.set_alarms(Some(io_local_app_sdk::alarms::Ringing { place: 1, minute: 9 * 60 + 41 }), None, None);
    after(1, "21_alarm_rings", &mut shell, &mut apps);
    dashboard::reset();
    let mut apps = IoLocalAppSet::new();
    let mut shell = IoLocalShell::new_active(&mut apps);
    shell.set_home(io_local_app_sdk::AppId::Dashboard, &mut apps);
    shell.set_clock(None, 0);
    after(90, "22_time_not_known", &mut shell, &mut apps);

    let (mut shell, mut apps) = day(11, 48);
    after(90, "03_in_a_meeting", &mut shell, &mut apps);

    let (mut shell, mut apps) = day(9, 41);
    dashboard::update_feed(dashboard::FIELD_AGENDA, b"");
    dashboard::update_feed(dashboard::FIELD_NEXT_REMINDER, b"");
    dashboard::update_feed(dashboard::FIELD_WEATHER, "57\u{b0}F Clear".as_bytes());
    rows(dashboard::FIELD_TODO, 2, &TODOS[1..3]);
    after(90, "04_empty_day", &mut shell, &mut apps);

    let (mut shell, mut apps) = day(19, 12);
    dashboard::update_feed(dashboard::FIELD_NEXT_REMINDER, b"");
    dashboard::update_feed(dashboard::FIELD_WEATHER, "48\u{b0}F Cloudy".as_bytes());
    dashboard::update(dashboard::FIELD_TODO, 0, 0, 2, b"");
    after(90, "05_evening_all_done", &mut shell, &mut apps);

    let (mut shell, mut apps) = day(9, 41);
    dashboard::update_feed(dashboard::FIELD_AGENTS, b"Needs you: Atlas - 2 working");
    after(90, "06_agent_needs_you", &mut shell, &mut apps);
    dashboard::uptime(2 * 3_600_000);
    after(30, "06a_agent_needs_you_old", &mut shell, &mut apps);

    let (mut shell, mut apps) = day(9, 41);
    dashboard::update_feed(
        dashboard::FIELD_NAV,
        b"670 ft\x1fTurn left onto Main St\x1f2.7 mi - 8 min - ETA 9:49 AM\x1fright onto Oak Ave\x1fto City Library\x1fleft",
    );
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"80687f00");
    dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"80688080508050b0");
    after(90, "07_navigating", &mut shell, &mut apps);

    // On foot, with the compass set up: the arrow shows the way to go against where the head
    // faces. The route runs east (90); the head faces 60, then turns to 130 and the arrow swings.
    let (mut shell, mut apps) = day(9, 41);
    dashboard::update_feed(
        dashboard::FIELD_NAV,
        b"670 ft\x1fTurn left onto Main St\x1f0.4 mi - 8 min - ETA 9:49 AM\x1fright onto Oak Ave\x1fto City Library\x1fleft\x1f90",
    );
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"80687f00");
    dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"80688080508050b0");
    shell.system_mut().compass_set_up = true;
    shell.system_mut().compass_true = true;
    shell.system_mut().compass_deg = Some(60);
    after(90, "07a_walking_arrow_30_right", &mut shell, &mut apps);
    shell.system_mut().compass_deg = Some(130);
    after(12, "07b_walking_arrow_turning", &mut shell, &mut apps);
    after(60, "07c_walking_arrow_40_left", &mut shell, &mut apps);
    shell.system_mut().compass_deg = Some(265);
    after(90, "07d_walking_arrow_behind", &mut shell, &mut apps);
    // The heading is lost: the turn's own arrow is back.
    shell.system_mut().compass_deg = None;
    after(30, "07e_walking_no_heading", &mut shell, &mut apps);

    // The crown goes down the to-dos; a press ticks the chosen one off, and it can be had back.
    let (mut shell, mut apps) = day(15, 20);
    dashboard::update_feed(dashboard::FIELD_NEXT_REMINDER, b"");
    rows(dashboard::FIELD_TODO, 2, &TODOS);
    run(90, &mut shell, &mut apps);
    shell.handle_input(CrownRotate(1), &mut apps);
    shell.handle_input(CrownRotate(1), &mut apps);
    after(30, "08_todo_chosen", &mut shell, &mut apps);
    shell.handle_input(CrownPress, &mut apps);
    after(8, "09_todo_struck", &mut shell, &mut apps);
    after(52, "10_todo_done_undo_line", &mut shell, &mut apps);

    let (mut shell, mut apps) = day(9, 41);
    dashboard::update_feed(dashboard::FIELD_PAUSE, b"605");
    shell.system_mut().ble_connected = false;
    shell.system_mut().battery_right_pct = 14;
    after(90, "11_paused_low_battery_no_phone", &mut shell, &mut apps);

    // An answer comes: the banner over home.
    let (mut shell, mut apps) = day(9, 41);
    run(90, &mut shell, &mut apps);
    let answer = "204\x1fc\x1f34860\x1fClaude: The river is about 1,240 miles long. It rises in the northern ranges and reaches the sea at Port Ellery.";
    if let Some(banner) = dashboard::update_for_banner(dashboard::FIELD_LIVE, 0, 0, 0, answer.as_bytes()) {
        shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(io_local_shell::own_card_toast(
            banner.title,
            banner.words.as_str(),
            banner.ms,
        )));
    }
    after(90, "12_banner_over_home", &mut shell, &mut apps);

    // "Look around" on: the marks at the edges, and the names once the head starts to turn.
    let (mut shell, mut apps) = day(9, 41);
    shell.system_mut().look_around = true;
    dashboard::update_feed(dashboard::FIELD_LIVE, b"206\x1fc\x1f34860\x1fThursday 10:00 is free for both of you.");
    after(90, "13_look_around_edge_marks", &mut shell, &mut apps);
    let mut yaw = 0.0f32;
    for step in 0..40 {
        // A few degrees to the right, slowly.
        let dt_s = 1.0 / 60.0;
        if step < 14 {
            yaw -= 20.0 * dt_s;
            let motion = ShellInput::ImuMotion { yaw_deg: yaw, pitch_deg: 0.0, roll_deg: 0.0, yaw_rate_dps: -20.0, pitch_rate_dps: 0.0, dt_s };
            shell.handle_input(motion, &mut apps);
        }
        shell.tick(dt_s, &mut apps);
    }
    after(0, "14_look_around_names", &mut shell, &mut apps);
    // On round to the page on that side, and the same to the other.
    for (name, way) in [("15_look_around_right_page", -1.0f32), ("16_look_around_left_page_day_line", 1.0)] {
        let dt_s = 1.0 / 60.0;
        let aim = way * 26.0;
        for _ in 0..360 {
            let rate = if (aim - yaw).abs() > 0.5 { (aim - yaw).signum() * 30.0 } else { 0.0 };
            yaw += rate * dt_s;
            let motion = ShellInput::ImuMotion { yaw_deg: yaw, pitch_deg: 0.0, roll_deg: 0.0, yaw_rate_dps: rate, pitch_rate_dps: 0.0, dt_s };
            shell.handle_input(motion, &mut apps);
            shell.tick(dt_s, &mut apps);
        }
        after(0, name, &mut shell, &mut apps);
    }
}

/// The Navigation page with no route, and the notifications' list with what clears it.
fn map(out: &std::path::Path, backend: &mut SoftBackend) {
    use ShellInput::{CrownRotate, CrownShortPress as CrownPress};
    std::fs::create_dir_all(out).unwrap();
    dashboard::reset();
    let mut apps = IoLocalAppSet::new();
    apps.nav = io_local_app_nav::NavApp::new_standby();
    let mut shell = IoLocalShell::new_active(&mut apps);
    let sys = shell.system_mut();
    (sys.ble_connected, sys.hour, sys.minute, sys.agents) = (true, 9, 41, true);
    (sys.compass_set_up, sys.compass_true, sys.compass_deg) = (true, true, Some(20));
    shell.set_home(io_local_app_sdk::AppId::Dashboard, &mut apps);
    let run = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        for _ in 0..90 {
            shell.tick(1.0 / 60.0, apps);
        }
    };
    // Four notifications: one opened, on what removes it; then the end of the list.
    for (from, body) in [("Dana", "The room is booked."), ("Sam", "Lunch at one?"), ("Priya", "The drawing is on your desk, with two notes on the second page."), ("Jo", "Running late")] {
        dashboard::notified_now("Messages", from, body);
    }
    run(&mut shell, &mut apps);
    let turn = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        shell.handle_input(CrownRotate(1), apps);
        run(shell, apps);
    };
    turn(&mut shell, &mut apps);
    if apps.dashboard().view() == dashboard::View::Glance {
        turn(&mut shell, &mut apps);
    }
    shell.handle_input(CrownPress, &mut apps);
    turn(&mut shell, &mut apps);
    draw("n1_list", out, &mut shell, &mut apps, backend);
    shell.handle_input(CrownPress, &mut apps);
    turn(&mut shell, &mut apps);
    draw("n2_remove", out, &mut shell, &mut apps, backend);
    shell.handle_input(CrownPress, &mut apps);
    run(&mut shell, &mut apps);
    for _ in 0..4 {
        turn(&mut shell, &mut apps);
    }
    draw("n3_clear_all", out, &mut shell, &mut apps, backend);
    shell.handle_input(CrownPress, &mut apps);
    run(&mut shell, &mut apps);
    draw("n4_press_again", out, &mut shell, &mut apps, backend);

    shell.open_menu(&mut apps);
    run(&mut shell, &mut apps);
    assert!(apps.hub.focus(io_local_app_hub::MenuTarget::App(io_local_app_sdk::AppId::Nav)));
    shell.handle_input(CrownPress, &mut apps);
    run(&mut shell, &mut apps);
    draw("m0_no_map", out, &mut shell, &mut apps, backend);
    // A made-up town: a block every 120 m, one wide street, one that bends, and a park without any.
    let point = |x: i32, y: i32| format!("{:02x}{:02x}", x.clamp(0, 255), y.clamp(0, 255));
    let mut town = vec![format!("0{}{}", point(0, 104), point(255, 116)), format!("1{}{}{}{}", point(150, 0), point(150, 120), point(168, 160), point(190, 255))];
    for block in 0..8 {
        let at = 20 + block * 24;
        town.push(format!("2{}{}", point(at, 20), point(at, if block == 3 { 100 } else { 230 })));
        town.push(format!("3{}{}", point(20, at), point(230, at)));
    }
    let town: Vec<&str> = town.iter().map(String::as_str).collect();
    rows(dashboard::FIELD_NAV_ROAD, 1, &town);
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"80747f00");
    dashboard::update_feed(dashboard::FIELD_NAV, b"w\x1fOld Market St\x1f\x1f\x1f\x1fmap");
    run(&mut shell, &mut apps);
    draw("m1_map", out, &mut shell, &mut apps, backend);
    shell.system_mut().compass_deg = Some(115);
    run(&mut shell, &mut apps);
    draw("m2_map_head_turned", out, &mut shell, &mut apps, backend);
    dashboard::update_feed(dashboard::FIELD_NAV, b"d42 mph\x1fOld Market St\x1f\x1f\x1f\x1fmap");
    run(&mut shell, &mut apps);
    draw("m2b_in_a_car", out, &mut shell, &mut apps, backend);
    shell.system_mut().compass_deg = None;
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"80740000");
    dashboard::update_feed(dashboard::FIELD_NAV, b"w\x1fOld Market St\x1f\x1f\x1f\x1fmap");
    run(&mut shell, &mut apps);
    draw("m2c_north_up", out, &mut shell, &mut apps, backend);
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"8074007f");
    let route = "670 ft\x1fTurn left onto Main St\x1f2.7 mi - 8 min - ETA 9:49 AM\x1fright onto Oak Ave\x1fto City Library\x1fleft\x1f\x1fd42 mph";
    dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"8074a074a0a0d0a0");
    dashboard::update_feed(dashboard::FIELD_NAV, route.as_bytes());
    run(&mut shell, &mut apps);
    draw("m5_route", out, &mut shell, &mut apps, backend);
    shell.handle_input(ShellInput::CrownLongPressStart, &mut apps);
    run(&mut shell, &mut apps);
    shell.handle_input(ShellInput::CrownLongPressEnd, &mut apps);
    run(&mut shell, &mut apps);
    draw("m6_route_home", out, &mut shell, &mut apps, backend);
    dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"");
    dashboard::update_feed(dashboard::FIELD_NAV, b"w\x1fOld Market St\x1f\x1f\x1f\x1fmap");
    shell.open_menu(&mut apps);
    run(&mut shell, &mut apps);
    assert!(apps.hub.focus(io_local_app_hub::MenuTarget::App(io_local_app_sdk::AppId::Nav)));
    shell.handle_input(CrownPress, &mut apps);
    // How much light the maps put out, by day and in the dark, with a few streets and with many.
    for (name, step) in [("town", 24), ("city", 9)] {
        let mut town = vec![format!("0{}{}", point(0, 104), point(255, 116)), format!("1{}{}{}{}", point(150, 0), point(150, 120), point(168, 160), point(190, 255))];
        for at in (20..=212).step_by(step) {
            town.push(format!("2{}{}", point(at, 20), point(at, 230)));
            town.push(format!("3{}{}", point(20, at), point(230, at)));
        }
        let town: Vec<&str> = town.iter().map(String::as_str).collect();
        rows(dashboard::FIELD_NAV_ROAD, step as u8, &town);
        for (light, lux) in [("day", 220), ("night", 5)] {
            shell.system_mut().ambient_lux = lux;
            dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"8074007f");
            dashboard::update_feed(dashboard::FIELD_NAV, b"d42 mph\x1fOld Market St\x1f\x1f\x1f\x1fmap");
            run(&mut shell, &mut apps);
            draw(&format!("light_idle_{name}_{light}"), out, &mut shell, &mut apps, backend);
            dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"8074a074a0a0d0a0");
            dashboard::update_feed(dashboard::FIELD_NAV, route.as_bytes());
            run(&mut shell, &mut apps);
            draw(&format!("light_route_{name}_{light}"), out, &mut shell, &mut apps, backend);
            shell.set_home(io_local_app_sdk::AppId::Dashboard, &mut apps);
            run(&mut shell, &mut apps);
            draw(&format!("light_drive_{name}_{light}"), out, &mut shell, &mut apps, backend);
            // Back to the dashboard, and to the page.
            shell.handle_input(ShellInput::CrownHoldProgress { holding: true, dt_s: 3.0 }, &mut apps);
            shell.handle_input(ShellInput::CrownLongPressEnd, &mut apps);
            run(&mut shell, &mut apps);
            draw(&format!("light_back_{name}_{light}"), out, &mut shell, &mut apps, backend);
            dashboard::update_feed(dashboard::FIELD_NAV, b"");
            dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"");
            shell.open_menu(&mut apps);
            run(&mut shell, &mut apps);
            assert!(apps.hub.focus(io_local_app_hub::MenuTarget::App(io_local_app_sdk::AppId::Nav)));
            shell.handle_input(CrownPress, &mut apps);
        }
    }
    shell.system_mut().ambient_lux = 220;
    dashboard::update_feed(dashboard::FIELD_NAV, b"w\x1fOld Market St\x1f\x1f\x1f\x1fmap");
    rows(dashboard::FIELD_NAV_ROAD, 2, &town);
    run(&mut shell, &mut apps);
    // As without a relay: the few streets found around the wearer.
    rows(dashboard::FIELD_NAV_ROAD, 2, &["2807480a0", "28074a074a088", "280746070", "2807480486048"]);
    run(&mut shell, &mut apps);
    draw("m3_map_phone_only", out, &mut shell, &mut apps, backend);
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"");
    dashboard::update_feed(dashboard::FIELD_NAV, b"\x1fOpen Lens on your phone to see the map\x1f\x1f\x1f\x1fmap");
    run(&mut shell, &mut apps);
    draw("m4_lens_not_open", out, &mut shell, &mut apps, backend);
}

fn main() {
    let mut backend = backend_with_font();
    if let Some(out) = flag("--map") {
        map(std::path::Path::new(&out), &mut backend);
        return;
    }
    if let Some(out) = flag("--focus") {
        focus(std::path::Path::new(&out), &mut backend);
        return;
    }
    let out: PathBuf = std::env::args().nth(1).filter(|arg| !arg.starts_with("--")).unwrap_or_else(|| "dashboard_frames".into()).into();
    std::fs::create_dir_all(&out).unwrap();
    let mut apps = IoLocalAppSet::new();
    let mut shell = IoLocalShell::new_active(&mut apps);
    shell.system_mut().ble_connected = true;
    shell.system_mut().hour = 15;
    shell.system_mut().minute = 4;

    dashboard::update_feed(dashboard::FIELD_MODE, b"REC 12m - Standup");
    dashboard::update_feed(dashboard::FIELD_WEATHER, "64\u{b0}F Clear \u{b7} H 68\u{b0} L 54\u{b0}".as_bytes());
    shell.system_mut().month = 12;
    shell.system_mut().day = 22;
    shell.system_mut().weekday = 2;
    dashboard::update_feed(dashboard::FIELD_TALLY, b"4 to-dos - 1 meeting written up today");
    dashboard::update_feed(dashboard::FIELD_AGENTS, b"2 working - 1 done");
    dashboard::update_feed(dashboard::FIELD_AGENDA, b"600 630 - Standup\n960 1020 935 Roadmap review");
    dashboard::update_feed(dashboard::FIELD_SUN, b"991");
    dashboard::update_feed(dashboard::FIELD_PLACE, b"Portland");
    dashboard::update_feed(dashboard::FIELD_HIGHLIGHT, b"Idempotent: doing it twice has the same effect as doing it once.");
    dashboard::update_feed(dashboard::FIELD_NEXT_EVENT, b"Roadmap review at 4:00 PM - leave by 3:35");
    dashboard::update_feed(dashboard::FIELD_QUICK_REPLIES, b"Yes\x1fContinue\x1fNo\x1fStop");
    rows(
        dashboard::FIELD_TODO,
        1,
        &[
            "Send the roadmap deck to the leadership group before the review\x1ftoday",
            "Call Sam about the relay outage\x1ftmrw",
            "Book flights\x1fFri 9:00 AM",
            "Renew passport\x1f",
        ],
    );
    rows(
        dashboard::FIELD_MEETING,
        1,
        &["Tue 3:00 PM\x1fRoadmap review\x1fWe agreed to ship the relay first and hold the firmware until it has booted on real glasses. Sam owns the rollout plan and will share it on Thursday."],
    );
    rows(dashboard::FIELD_AGENT, 1, &["blocked\x1frelay", "working\x1fglasses firmware"]);
    dashboard::update(
        dashboard::FIELD_AGENT_REPLY,
        0,
        2,
        1,
        b"Needs you: wants to restart the relay service to pick up the new route. Nothing is recording right now.",
    );

    let mut step = |name: &str, inputs: &[ShellInput], shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        for input in inputs {
            // Each turn is one of its own: the crown has stopped before it.
            for _ in 0..if matches!(input, ShellInput::CrownRotate(_)) { 30 } else { 0 } {
                shell.tick(1.0 / 60.0, apps);
            }
            shell.handle_input(*input, apps);
            // A long press is held a second; anything else is over at once.
            let frames = if matches!(input, ShellInput::CrownLongPressStart) { 60 } else { 6 };
            for _ in 0..frames {
                shell.tick(1.0 / 60.0, apps);
            }
        }
        for _ in 0..90 {
            shell.tick(1.0 / 60.0, apps);
        }
        render_mono(shell, apps, &mut backend);
        let path = out.join(format!("{name}.png"));
        write_waveguide_png(&path, backend.pixels(), WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
        println!("{}", path.display());
    };
    use ShellInput::{CrownLongPressEnd as Release, CrownLongPressStart as Hold, CrownRotate as Turn, CrownShortPress as Press};
    // As on the glasses: the dashboard is home. One press is the app menu, which opens on
    // Dashboard; the items after it are To-dos, Live, Agents and the day; a long press goes home
    // again; and a turn of the crown at home brings the short list of what the menu has no item
    // for.
    shell.set_home(io_local_app_sdk::AppId::Dashboard, &mut apps);
    shell.system_mut().agents = true;
    step("01_home", &[], &mut shell, &mut apps);
    step("02_app_menu", &[Press], &mut shell, &mut apps);
    step("03_todos", &[Turn(1), Press], &mut shell, &mut apps);
    step("04_day", &[Hold, Release, Press, Turn(5), Press], &mut shell, &mut apps);
    step("05_meeting", &[Turn(1)], &mut shell, &mut apps);
    step("06_meeting_actions", &[Press], &mut shell, &mut apps);
    step("07_agents", &[Hold, Release, Press, Turn(4), Press], &mut shell, &mut apps);
    step("08_agent", &[Press], &mut shell, &mut apps);
    step("08a_agent_past_the_top", &[Turn(-1)], &mut shell, &mut apps);
    // The same page with agents on three computers, and the crown turned to the next of them.
    rows(
        dashboard::FIELD_AGENT,
        2,
        &[
            "blocked\x1frelay\x1fThis computer",
            "working\x1fglasses firmware\x1fThis computer",
            "done\x1foffice: Move the data to the new disk\x1foffice",
            "idle\x1foffice: site\x1foffice",
            "working\x1foffice: docs\x1foffice",
            "blocked\x1flab: nightly build\x1flab",
        ],
    );
    step("08b_agents_on_servers", &[Hold, Release, Press, Turn(4), Press], &mut shell, &mut apps);
    step("08c_the_next_server", &[Turn(1), Turn(1)], &mut shell, &mut apps);
    step("08d_opened", &[Press], &mut shell, &mut apps);
    dashboard::update_feed(dashboard::FIELD_LIVE, b"200\x1fh\x1f54200\x1fso the plan is to ship the relay first");
    dashboard::update_feed(dashboard::FIELD_LIVE, b"201\x1fc\x1f54205\x1fIdempotent: doing it twice has the same effect as doing it once.");
    dashboard::update_feed(dashboard::FIELD_LIVE, b"202\x1ft\x1f54210\x1fSam: send the deck by Thursday");
    step("09_live", &[Hold, Release, Press, Turn(2), Press], &mut shell, &mut apps);
    step("10_more", &[Press, Turn(1), Turn(1), Turn(1), Turn(1), Turn(1)], &mut shell, &mut apps);
    dashboard::notified("Teams", "Priya", "Can you join the 4pm early?", 902);
    step("11_notifications", &[Press], &mut shell, &mut apps);
    // Past the top, once: it asks. Again, and it is the list.
    step("11a_notifications_past_the_top", &[Turn(-1)], &mut shell, &mut apps);
    step("11b_waited", &[Release], &mut shell, &mut apps);
    // The history with more in it, one of them opened, and a button on the phone chosen.
    dashboard::clock(15, 4);
    for (uid, app, from, body, positive, negative) in [
        (1, "Mail", "Luis Ortega", "Q3 numbers attached", "", "Delete"),
        (2, "Phone", "Dana Whitfield", "Incoming call", "Answer", "Decline"),
        (3, "Messages", "Dana Whitfield", "The car is at the north gate, not the south one. Take the lift to level two, turn left at the bakery and go out by the glass doors. I have your bag and the tickets, so come straight there.", "", "Clear"),
    ] {
        dashboard::from_phone(dashboard::FromPhone::New(dashboard::Seen { uid: Some(uid), app, from, body, positive, negative }));
    }
    step("11c_history", &[Turn(-1), Turn(-1), Turn(-1)], &mut shell, &mut apps);
    step("11d_opened", &[Press], &mut shell, &mut apps);
    step("11e_button_chosen", &[Turn(1)], &mut shell, &mut apps);
    step("11f_sent_to_the_phone", &[Press], &mut shell, &mut apps);
    step("11g_a_call", &[Turn(-1), Turn(-1), Turn(1), Press, Turn(1), Turn(1)], &mut shell, &mut apps);
    step("11h_cleared", &[Turn(-1), Turn(-1), Turn(-1), Turn(-1), Hold, Release], &mut shell, &mut apps);
    step("12_ask", &[Turn(-1), Turn(-1), Turn(1), Press], &mut shell, &mut apps);
    step("13_translate", &[Turn(1), Turn(1), Turn(1), Press], &mut shell, &mut apps);
    step("14_home_again", &[Hold, Release], &mut shell, &mut apps);

    // "Look around", switched on: the head is turned along a track and the lens drawn on the
    // way. These go to the directory named by `--look`, and are left out when none is.
    let Some(out) = flag("--look").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&out).unwrap();
    shell.system_mut().look_around = true;
    dashboard::update_feed(dashboard::FIELD_TIMERS, b"54000\x1f54420 tea");
    let mut yaw = 0.0f32;
    // Turn the head `deg` to the right (left if negative) at `dps`, then hold it still.
    let mut head = |deg: f32, dps: f32, rest_s: f32, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        let dt_s = 1.0 / 60.0;
        let frames = (deg.abs() / dps / dt_s).round() as usize;
        for frame in 0..frames + (rest_s / dt_s) as usize {
            if frame < frames {
                // Yaw grows to the left, as the glasses' own does.
                let yaw_rate_dps = -dps * deg.signum();
                yaw += yaw_rate_dps * dt_s;
                let motion = ShellInput::ImuMotion { yaw_deg: yaw, pitch_deg: 0.0, roll_deg: 0.0, yaw_rate_dps, pitch_rate_dps: 0.0, dt_s };
                shell.handle_input(motion, apps);
            }
            shell.tick(dt_s, apps);
        }
    };
    let mut draw = |name: &str, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        render_mono(shell, apps, &mut backend);
        let path = out.join(format!("{name}.png"));
        write_waveguide_png(&path, backend.pixels(), WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
        println!("{}", path.display());
    };
    // At rest: home, with a small mark at each edge that has something beside it.
    head(1.0, 10.0, 1.5, &mut shell, &mut apps);
    draw("1_centre", &mut shell, &mut apps);
    // The head starts to the right, and then to the left: the edge says what is there.
    head(4.0, 20.0, 0.1, &mut shell, &mut apps);
    draw("2_edge_hint_right", &mut shell, &mut apps);
    head(-8.0, 20.0, 0.1, &mut shell, &mut apps);
    draw("3_edge_hint_left", &mut shell, &mut apps);
    head(4.0, 20.0, 2.0, &mut shell, &mut apps);
    // A glance to the right, caught half way, and then come to rest on the newest card.
    head(10.5, 70.0, 0.0, &mut shell, &mut apps);
    draw("4_mid_turn", &mut shell, &mut apps);
    head(7.5, 70.0, 0.5, &mut shell, &mut apps);
    draw("5_side_page_right", &mut shell, &mut apps);
    // Back to home, and a glance to the left: the timer and the rest of today.
    head(-18.0, 70.0, 0.5, &mut shell, &mut apps);
    draw("6_back_home", &mut shell, &mut apps);
    head(-18.0, 70.0, 0.5, &mut shell, &mut apps);
    draw("7_side_page_left", &mut shell, &mut apps);
    // Left there, it gives way to home though the head has not turned back.
    head(0.0, 1.0, 7.5, &mut shell, &mut apps);
    draw("8_held_then_home", &mut shell, &mut apps);
}
