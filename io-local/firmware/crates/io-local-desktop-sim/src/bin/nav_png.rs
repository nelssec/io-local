//! Draw the Navigation app's pages with the simulator's software renderer:
//!
//!     cargo run --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin nav_png -- <out-dir>
//!
//! Each picture is written twice: as the glasses draw it, and dim, as at night.

use std::path::Path;

use io_local_app_dashboard as dashboard;
use io_local_app_hub::MenuTarget;
use io_local_app_sdk::AppId;
use io_local_desktop_sim::IoLocalAppSet;
use io_local_desktop_sim::png_out::{WAVEGUIDE_H, WAVEGUIDE_W, write_waveguide_png};
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_shell::{IoLocalShell, ShellInput};
use io_local_ui::{RenderBackend, StereoPainter, TextAlign, luma};

fn write(out: &Path, name: &str, pixels: &[u8]) {
    let path = out.join(format!("{name}.png"));
    write_waveguide_png(&path, pixels, WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
    println!("{} ({} pixels lit)", path.display(), pixels.iter().filter(|at| **at > 0).count());
}

const TURNS: [(&str, &str); 24] = [
    ("s", "straight"), ("tl", "left"), ("tr", "right"), ("bl", "slight l"), ("br", "slight r"), ("hl", "sharp l"), ("hr", "sharp r"), ("ul", "u-turn"),
    ("kl", "keep l"), ("kr", "keep r"), ("xr", "exit r"), ("xl", "exit l"), ("mr", "merge r"), ("ml", "merge l"), ("a", "arrive"), ("o00", "round."),
    ("o12", "1st"), ("o20", "2nd"), ("o31", "3rd"), ("o36", "3rd"), ("o45", "4th"), ("o44", "back"), ("o27", "2nd"), ("ur", "u-turn r"),
];

fn main() {
    let out = std::env::args().nth(1).expect("the folder to write to");
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let font = std::env::var("IO_LOCAL_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSans-Regular.ttf".into());
    let mut backend = SoftBackend::with_font_path(Some(Path::new(&font))).expect("a TrueType font");
    for (name, scale) in [("turns_small", 1.15f32), ("turns_large", 1.8)] {
        backend.clear(0);
        let mut painter = StereoPainter::new(&mut backend);
        for (at, (code, words)) in TURNS.iter().enumerate() {
            let (x, y) = (36.0 + (at % 8) as f32 * 66.0, 34.0 + (at / 8) as f32 * 72.0);
            dashboard::turns::draw_turn(&mut painter, x, y, scale, "", code, 1.0);
            painter.draw_text(words, x, y + 34.0, 11, luma::DIM, 255, TextAlign::Center);
        }
        write(out, name, backend.pixels());
    }
    pages(out, &mut backend);
}

/// A made-up town: a block every 120 m, one wide street, one that bends, and a park without any.
fn town() -> Vec<String> {
    let point = |x: i32, y: i32| format!("{:02x}{:02x}", x.clamp(0, 255), y.clamp(0, 255));
    let mut town = vec![format!("0{}{}", point(0, 104), point(255, 116)), format!("1{}{}{}{}", point(150, 0), point(150, 120), point(168, 160), point(190, 255))];
    for block in 0..8 {
        let at = 20 + block * 24;
        town.push(format!("2{}{}", point(at, 20), point(at, if block == 3 { 100 } else { 230 })));
        town.push(format!("3{}{}", point(20, at), point(230, at)));
    }
    town
}

/// The Navigation page, worked with the crown as on the glasses.
fn pages(out: &Path, backend: &mut SoftBackend) {
    use ShellInput::{CrownRotate as Turn, CrownShortPress as Press};
    use dashboard::{FIELD_NAV, FIELD_NAV_AHEAD, FIELD_NAV_POSE, FIELD_NAV_ROAD, FIELD_NAV_ROUTE, update_feed};
    dashboard::reset();
    let mut apps = IoLocalAppSet::new();
    apps.nav = io_local_app_nav::NavApp::new_standby();
    let mut shell = IoLocalShell::new_active(&mut apps);
    let sys = shell.system_mut();
    (sys.ble_connected, sys.hour, sys.minute) = (true, 9, 41);
    let wait = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| (0..90).for_each(|_| shell.tick(1.0 / 60.0, apps));
    let put = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, input: ShellInput| {
        shell.handle_input(input, apps);
        wait(shell, apps);
    };
    let mut draw = |name: &str, shell: &mut IoLocalShell, apps: &mut IoLocalAppSet| {
        // By day, and with the brightness turned down as at night.
        for (night, brightness) in [("", 200), ("_dim", 40)] {
            shell.system_mut().brightness = brightness;
            wait(shell, apps);
            backend.clear(0);
            shell.render(&mut StereoPainter::new(backend), apps);
            write(out, &format!("{name}{night}"), backend.pixels());
        }
    };
    shell.open_menu(&mut apps);
    wait(&mut shell, &mut apps);
    assert!(apps.hub.focus(MenuTarget::App(AppId::Nav)));
    put(&mut shell, &mut apps, Press);

    let town = town();
    for (row, road) in town.iter().enumerate() {
        dashboard::update(FIELD_NAV_ROAD, row as u8, town.len() as u8, 1, road.as_bytes());
    }
    let walk = b"w\x1fOld Market St\x1f\x1f\x1f\x1fmap";
    update_feed(FIELD_NAV_POSE, b"80747f00");
    update_feed(FIELD_NAV, walk);
    draw("map_walking", &mut shell, &mut apps);
    dashboard::update_feed(dashboard::FIELD_NAV_MARKS, b"f8c84f5a7ah9878t6a70t6b71");
    draw("map_signs", &mut shell, &mut apps);
    put(&mut shell, &mut apps, Press);
    draw("menu_walking", &mut shell, &mut apps);
    put(&mut shell, &mut apps, Press);
    update_feed(dashboard::FIELD_VOICE, b"listening");
    draw("find_listening", &mut shell, &mut apps);
    update_feed(dashboard::FIELD_VOICE, b"idle");
    update_feed(dashboard::FIELD_NAV_NEAR, b"Looking for petrol station");
    draw("find_looking", &mut shell, &mut apps);
    update_feed(dashboard::FIELD_NAV_NEAR, b"petrol station\x1f0.4 mi Shell\x1f0.7 mi Chevron\x1f1.2 mi Costco Gas\x1f1.9 mi 76\x1f2.3 mi Arco\x1f3.1 mi Space Age Fuel");
    put(&mut shell, &mut apps, Turn(1));
    draw("find_places", &mut shell, &mut apps);
    (0..6).for_each(|_| put(&mut shell, &mut apps, Turn(1)));
    put(&mut shell, &mut apps, Press);

    update_feed(FIELD_NAV_ROUTE, b"80708080807c9c7c9c9c9cc0");
    let route = b"670 ft\x1fTurn right onto Oak Ave\x1f2.7 mi - 8 min - ETA 9:49 AM\x1fleft\x1fto City Library\x1fright\x1f\x1fd42 mph\x1f\x1ftr";
    update_feed(FIELD_NAV, route);
    draw("map_route_driving", &mut shell, &mut apps);
    put(&mut shell, &mut apps, Turn(1));
    draw("map_zoom_out", &mut shell, &mut apps);
    (0..3).for_each(|_| put(&mut shell, &mut apps, Turn(-1)));
    draw("map_zoom_in", &mut shell, &mut apps);
    (0..2).for_each(|_| put(&mut shell, &mut apps, Turn(1)));
    put(&mut shell, &mut apps, Press);
    draw("menu_driving", &mut shell, &mut apps);
    let choose = |shell: &mut IoLocalShell, apps: &mut IoLocalAppSet, row: &str| {
        let at = apps.nav.menu_rows().iter().position(|words| *words == row).unwrap();
        for _ in 0..at {
            shell.handle_input(Turn(1), apps);
        }
        put(shell, apps, Press);
    };
    choose(&mut shell, &mut apps, "Road ahead");
    draw("road_ahead", &mut shell, &mut apps);
    put(&mut shell, &mut apps, Turn(-1));
    draw("road_ahead_closer", &mut shell, &mut apps);
    put(&mut shell, &mut apps, Turn(1));
    put(&mut shell, &mut apps, Press);
    choose(&mut shell, &mut apps, "Speed and bends");
    update_feed(FIELD_NAV_AHEAD, b"r3 300 ft\x1fl1 1000 ft");
    draw("speed_bends", &mut shell, &mut apps);
    update_feed(FIELD_NAV_AHEAD, b"l2 now");
    update_feed(FIELD_NAV, b"0.4 mi\x1fAt the roundabout, take the third exit\x1f12 km - 14 min - ETA 9:55 AM\x1f\x1f\x1froundabout\x1f\x1fd104 km/h\x1f\x1fo36");
    draw("speed_roundabout", &mut shell, &mut apps);
    update_feed(FIELD_NAV_AHEAD, b"");
    update_feed(FIELD_NAV, b"d38 mph\x1f\x1f\x1f\x1f\x1fmap");
    draw("speed_no_route", &mut shell, &mut apps);
}
