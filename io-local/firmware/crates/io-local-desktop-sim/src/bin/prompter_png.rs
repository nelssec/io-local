//! Pictures of the teleprompter, drawn by the same code the glasses run.
//!
//! `cargo run --offline --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --bin prompter_png -- <dir>`

use std::path::{Path, PathBuf};

use io_local_app_prompter::desk::{self, Desk, PAGE};
use io_local_app_sdk::AppId;
use io_local_desktop_sim::IoLocalAppSet;
use io_local_desktop_sim::png_out::{WAVEGUIDE_H, WAVEGUIDE_W, write_waveguide_png};
use io_local_desktop_sim::scenes::render_mono;
use io_local_desktop_sim::soft_backend::SoftBackend;
use io_local_layout::link::{Info, Keep, NotKept};
use io_local_protocol::{AppPayload, Follow, PrompterMessage};
use io_local_protocol::notify::{NotificationToast, NotifyAppKind, NotifyMessage};
use io_local_shell::{IoLocalShell, ShellInput};

const FONTS: [&str; 2] = ["/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto/NotoSans-Regular.ttf"];

#[derive(Default)]
struct Table(std::collections::BTreeMap<u8, Vec<u8>>);

impl Keep for Table {
    fn info(&mut self, _slot: u8) -> Info {
        Info::EMPTY
    }
    fn read(&mut self, slot: u8, out: &mut [u8; PAGE]) -> Option<usize> {
        let bytes = self.0.get(&slot)?;
        out[..bytes.len()].copy_from_slice(bytes);
        Some(bytes.len())
    }
    fn put(&mut self, slot: u8, what: Option<(&str, &[u8])>) -> Result<bool, NotKept> {
        self.0.insert(slot, what.unwrap().1.to_vec());
        Ok(true)
    }
}

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    desk: Desk,
    table: Table,
    backend: SoftBackend,
    out: PathBuf,
}

impl Rig {
    fn new(out: &Path, scripts: &[(&str, String)]) -> Self {
        let backend = FONTS.iter().find_map(|path| SoftBackend::with_font_path(Some(Path::new(path))).ok()).unwrap_or_else(SoftBackend::without_font);
        let (mut desk, mut table) = (Desk::new(), Table::default());
        desk.start(&mut table);
        for (name, text) in scripts {
            let mut begin = vec![1, 7, desk::BEGIN, 1, 0];
            begin.extend((text.len() as u16).to_le_bytes());
            begin.extend(desk::crc(0, text.as_bytes()).to_le_bytes());
            begin.extend(name.as_bytes());
            desk.take(&begin).unwrap();
            for page in 0..text.len().div_ceil(PAGE) {
                let end = text.len().min((page + 1) * PAGE);
                for at in (page * PAGE..end).step_by(400) {
                    let mut part = vec![1, 7, desk::PART, 1];
                    part.extend((at as u16).to_le_bytes());
                    part.extend(&text.as_bytes()[at..end.min(at + 400)]);
                    desk.take(&part).unwrap();
                }
                while desk.waits() {
                    desk.work(&mut table).unwrap();
                }
            }
        }
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        shell.set_home(AppId::Dashboard, &mut apps);
        shell.open_menu(&mut apps);
        let mut rig = Self { shell, apps, desk, table, backend, out: out.to_path_buf() };
        rig.rest(1.0);
        rig.input(ShellInput::CrownRotate(-3));
        rig.input(ShellInput::CrownShortPress);
        rig.rest(1.0);
        rig
    }

    fn rest(&mut self, s: f32) {
        for _ in 0..(s * 50.0) as usize {
            self.shell.tick(0.02, &mut self.apps);
            self.apps.prompter.look(&mut self.desk);
            self.apps.prompter.load(&self.desk, &mut self.table);
        }
    }

    fn input(&mut self, input: ShellInput) {
        self.shell.handle_input(input, &mut self.apps);
        self.rest(0.02);
    }

    fn voice(&mut self, how: Follow, lines: bool, word: u16) {
        let message = PrompterMessage::Follow { slot: 1, how, lines, word, pace: 130 };
        self.shell.on_app_payload(&AppPayload::Prompter(message), &mut self.apps);
        self.rest(0.46);
    }

    fn save(&mut self, name: &str) {
        render_mono(&mut self.shell, &mut self.apps, &mut self.backend);
        let path = self.out.join(format!("{name}.png"));
        write_waveguide_png(&path, self.backend.pixels(), WAVEGUIDE_W, WAVEGUIDE_H, 2).unwrap();
        println!("{}", path.display());
    }
}

fn main() {
    use ShellInput::{CrownRotate as Turn, CrownShortPress as Press, TempleTap as Tap};
    let out = PathBuf::from(std::env::args().nth(1).expect("the directory to write to"));
    std::fs::create_dir_all(&out).unwrap();
    let talk = "Good evening, and thank you all for coming out on a night like this one.\n\nWhen we started, there were four of us in a room with one window. We had a kettle, a borrowed table and no idea what we were doing.\n\nTonight there are three hundred of you. So first, a few words of thanks. To my wife, who heard every version of this.\n\nAnd to everyone who asked the same question twice, because the second time we listened.";
    let scripts = [
        ("Opening night", talk.to_string()),
        ("Planning committee, the rear wall", talk.repeat(9)),
        ("Toast for the wedding", talk.repeat(3)),
        ("Quarterly review", talk.repeat(20)),
    ];

    Rig::new(&out, &[]).save("prompter_01_no_scripts");
    let mut rig = Rig::new(&out, &scripts);
    rig.save("prompter_02_list");
    rig.input(Turn(2));
    rig.save("prompter_03_list_third");
    rig.input(Press);
    rig.rest(0.5);
    rig.save("prompter_04_opens_by_hand");
    rig.input(Turn(3));
    rig.rest(1.0);
    rig.save("prompter_05_by_hand_three_lines_on");
    rig.input(Press);
    rig.rest(6.0);
    rig.save("prompter_06_scrolling");
    rig.input(Turn(2));
    rig.rest(0.4);
    rig.save("prompter_07_speed_changed");
    let (mut sender, mut preview) = (heapless::String::new(), heapless::String::new());
    sender.push_str("Marguerite").unwrap();
    preview.push_str("We are in the second row, on the left").unwrap();
    rig.shell.on_notify_message(NotifyMessage::Toast(NotificationToast { id: 8, app: NotifyAppKind::Calendar, ttl_ms: 5_000, sender, preview, icon_16x16: None }));
    rig.rest(1.5);
    rig.save("prompter_08_under_a_banner");
    rig.input(Press);
    rig.rest(6.0);
    rig.input(Tap);
    rig.rest(1.0);
    rig.save("prompter_09_back_a_paragraph");
    rig.input(Turn(200));
    rig.rest(1.0);
    rig.save("prompter_10_the_end");

    // With a phone that can follow the voice.
    use Follow::{Hears, Paused, Waits};
    let mut rig = Rig::new(&out, &scripts);
    rig.shell.system_mut().ble_connected = true;
    rig.input(Press);
    rig.rest(0.5);
    rig.voice(Waits, false, 0);
    rig.save("prompter_11_follow_on_offer");
    rig.input(Press);
    rig.rest(0.5);
    rig.save("prompter_12_waiting_for_the_voice");
    for word in 1..=24 {
        rig.voice(Hears, false, word);
    }
    rig.save("prompter_13_following");
    rig.input(Turn(1));
    rig.rest(1.0);
    rig.save("prompter_14_the_crown_took_over");
    rig.voice(Paused, false, 0);
    rig.save("prompter_15_listening_paused");

    // One line at a time.
    let mut rig = Rig::new(&out, &scripts);
    rig.shell.system_mut().ble_connected = true;
    rig.input(Press);
    rig.rest(0.5);
    rig.voice(Waits, true, 0);
    rig.input(Press);
    rig.rest(0.5);
    rig.save("prompter_16_one_line");
    rig.voice(Hears, true, 6);
    rig.rest(1.0);
    rig.save("prompter_17_the_next_line");
    rig.voice(Hears, true, 14);
    rig.rest(1.0);
    rig.save("prompter_18_a_short_line");
    rig.input(Press);
    rig.input(Turn(1));
    rig.rest(1.0);
    rig.save("prompter_19_one_line_paused");
}
