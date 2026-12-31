//! Pictures of the app menu and the settings list, drawn by the same code the glasses run, for
//! looking at beside the design's mock-ups.
//!
//! `cargo run --offline --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin menu_png -- <dir>`

use std::path::{Path, PathBuf};

use io_local_app_sdk::AppId;
use io_local_desktop_sim::IoLocalAppSet;
use io_local_desktop_sim::png_out::{WAVEGUIDE_H, WAVEGUIDE_W, write_waveguide_png};
use io_local_desktop_sim::scenes::render_mono;
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_shell::{IoLocalShell, ShellInput};

const DT: f32 = 1.0 / 60.0;
const FONTS: [&str; 2] =
    ["/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto/NotoSans-Regular.ttf"];

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    backend: SoftBackend,
    out: PathBuf,
    yaw: f32,
    pitch: f32,
}

impl Rig {
    fn new(out: &Path) -> Self {
        let backend = FONTS
            .iter()
            .find_map(|path| SoftBackend::with_font_path(Some(Path::new(path))).ok())
            .unwrap_or_else(SoftBackend::without_font);
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        shell.set_home(AppId::Dashboard, &mut apps);
        let sys = shell.system_mut();
        (sys.battery_left_pct, sys.battery_right_pct, sys.brightness) = (82, 80, 153);
        sys.agents = true;
        Self { shell, apps, backend, out: out.to_path_buf(), yaw: 0.0, pitch: 0.0 }
    }

    fn rest(&mut self, s: f32) {
        for _ in 0..(s / DT).round() as usize {
            self.shell.tick(DT, &mut self.apps);
        }
    }

    fn steps(&mut self, n: i16) {
        self.shell.handle_input(ShellInput::CrownRotate(n), &mut self.apps);
        self.rest(0.6);
    }

    /// Turn the head `right` degrees and pitch it `down` degrees, at 12 degrees a second.
    fn head(&mut self, right: f32, down: f32) {
        let frames = ((right.abs().max(down.abs()) / 12.0) / DT).ceil().max(1.0) as usize;
        for i in 0..=frames {
            let moving = i < frames;
            if moving {
                self.yaw -= right / frames as f32;
                self.pitch -= down / frames as f32;
            }
            let rate = |deg: f32| if moving { -12.0 * deg.signum() * (deg != 0.0) as u8 as f32 } else { 0.0 };
            self.shell.handle_input(
                ShellInput::ImuMotion {
                    yaw_deg: self.yaw,
                    pitch_deg: self.pitch,
                    roll_deg: 0.0,
                    yaw_rate_dps: rate(right),
                    pitch_rate_dps: rate(down),
                    dt_s: DT,
                },
                &mut self.apps,
            );
            self.shell.tick(DT, &mut self.apps);
        }
    }

    fn save(&mut self, name: &str) {
        render_mono(&mut self.shell, &mut self.apps, &mut self.backend);
        let path = self.out.join(format!("{name}.png"));
        write_waveguide_png(&path, self.backend.pixels(), WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
        println!("{}", path.display());
    }

    fn menu(out: &Path) -> Self {
        let mut rig = Self::new(out);
        rig.shell.open_menu(&mut rig.apps);
        rig.head(0.0, 0.0);
        rig.rest(0.6);
        rig
    }

    fn settings(out: &Path) -> Self {
        let mut rig = Self::new(out);
        rig.shell.open_settings(&mut rig.apps);
        rig.head(0.0, 0.0);
        rig.rest(0.6);
        rig
    }
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("the directory to write to"));
    std::fs::create_dir_all(&out).unwrap();

    // As it opens: the Dashboard, in the middle of the row, the way home.
    let mut rig = Rig::menu(&out);
    rig.save("menu_01_opens_on_dashboard");

    // At rest after steps of the crown (the mock-up's "at rest"): round the right end of the row
    // to Navigation, its left end.
    rig.steps(6);
    rig.save("menu_02_rest_navigation");

    // Mid-tilt: 55 % of the way to the next item; the caret is between two stops.
    rig.head(3.52, 0.0);
    rig.save("menu_03_mid_tilt");

    // After moving one item with the head.
    rig.head(2.88, 0.0);
    rig.rest(0.8);
    rig.save("menu_04_moved_one_apps");

    // The right end of the row, and Translate two before it.
    let mut rig = Rig::menu(&out);
    rig.steps(5);
    rig.save("menu_09_right_end_day");
    rig.steps(-2);
    rig.save("menu_10_translate");

    // One step back from the Dashboard: Ask, and Settings beyond it.
    let mut rig = Rig::menu(&out);
    rig.steps(-1);
    rig.save("menu_05a_ask");
    rig.steps(-1);
    rig.save("menu_05_settings");
    rig.steps(-1);
    rig.save("menu_05b_teleprompter");

    // Hold to open, the ring half full.
    let mut rig = Rig::menu(&out);
    rig.shell.system_mut().dwell_open = true;
    rig.steps(6);
    rig.head(6.4, 0.0);
    rig.rest(0.4 + 0.6 - 0.14);
    rig.save("menu_06_dwell_half");

    // Where there are no coding agents to show: ten items, opening on the Dashboard as well.
    let mut rig = Rig::new(&out);
    rig.shell.system_mut().agents = false;
    rig.shell.open_menu(&mut rig.apps);
    rig.head(0.0, 0.0);
    rig.rest(0.6);
    rig.save("menu_07_no_agents");
    rig.steps(2);
    rig.save("menu_08_no_agents_live");

    // Settings: as it opens, then two rows down by head, then further by the crown.
    let mut rig = Rig::settings(&out);
    rig.steps(1);
    rig.save("settings_01_focus");
    rig.head(0.0, 2.2);
    rig.save("settings_02_mid_tilt");
    rig.steps(5);
    rig.save("settings_03_quiet_home");
    rig.steps(4);
    rig.save("settings_04_end_roll_back");
    let mut rig = Rig::settings(&out);
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.rest(0.3);
    rig.save("settings_05_value_open");

    // Lining the two pictures up: the row, and its page.
    let mut rig = Rig::settings(&out);
    rig.steps(14);
    rig.save("eyes_01_row");
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.steps(2);
    rig.save("eyes_02_left");
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.steps(-1);
    rig.save("eyes_03_sideways");

    // An answer longer than the band, as it comes and read to its end.
    let mut rig = Rig::new(&out);
    let mut toast = io_local_protocol::notify::NotificationToast {
        id: 9,
        app: io_local_protocol::notify::NotifyAppKind::Generic,
        ttl_ms: 16_000,
        sender: Default::default(),
        preview: Default::default(),
        icon_16x16: None,
    };
    let _ = toast.sender.push_str("Claude");
    let _ = toast.preview.push_str(
        "The museum on the harbour opens at ten and closes at six, on Thursdays at nine. Tickets are 18 dollars, free for children. The tram from the station takes twelve minutes, and the last one back leaves at half past eleven. Bring warm clothes.",
    );
    rig.shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(toast));
    rig.rest(1.0);
    rig.save("banner_01_long_answer");
    rig.steps(20);
    rig.save("banner_02_read_to_its_end");
}
