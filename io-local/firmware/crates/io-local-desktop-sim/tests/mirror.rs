//! The mirror on pictures the glasses really draw: what arrives is what was shown, how many bytes
//! it takes, and that the mark which says it is on changes nothing else.
//!
//! One test in its own process: the dashboard's board is one for the whole program. With
//! `-- --nocapture` it prints the sizes.

use io_local_app_dashboard as dashboard;
use io_local_app_sdk::AppId;
use io_local_desktop_sim::scenes::render_mono;
use io_local_desktop_sim::{IoLocalAppSet, SoftBackend};
use io_local_display::{CANVAS_BUFFER_BYTES, MARGIN_LEFT_BYTES, STRIDE};
use io_local_gpu::pack::{DitherMode, pack_l8_to_gray4};
use io_local_protocol::AppPayload;
use io_local_protocol::hosted::{Align, FrameWriter, HostedApp, HostedMessage, Op, Tone, frame_part};
use io_local_protocol::mirror::{Around, FRAME_MAX, Frame, HEIGHT, Mirror, PIECE_HEAD, Picture, ROW, Seen, Viewer, WIDTH};
use io_local_shell::{IoLocalShell, ShellInput};

/// What one notification carries, and the bytes around it on the link (RNLink and ATT).
const PIECE: usize = 234;
/// `study-bluetooth-link.md`: 57 KB/s was read off a speed test; 25 KB/s is a careful guess for a
/// busy link. Neither was measured for this.
const RATES: [f64; 2] = [25_000.0, 57_000.0];

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    backend: SoftBackend,
    /// As the display keeps it: with its margins.
    canvas: Vec<u8>,
    mirror: Box<Mirror>,
    frame: Box<Frame>,
    viewer: Box<Viewer>,
    ms: u32,
    said: Vec<(String, usize, usize)>,
    /// What went over the link, picture by picture, for the readers in JavaScript.
    sent: Vec<(String, u32)>,
}

impl Rig {
    fn new() -> Self {
        dashboard::reset();
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        let sys = shell.system_mut();
        (sys.ble_connected, sys.hour, sys.minute) = (true, 9, 41);
        (sys.month, sys.day, sys.weekday) = (10, 14, 2);
        sys.agents = true;
        (sys.battery_left_pct, sys.battery_right_pct) = (82, 80);
        sys.mirroring = true;
        dashboard::update_feed(dashboard::FIELD_WEATHER, "54\u{b0}F Partly Cloudy".as_bytes());
        dashboard::update_feed(dashboard::FIELD_AGENDA, b"540 570 - Stand-up\n690 750 - Design review\n840 900 - Supplier call");
        dashboard::update_feed(dashboard::FIELD_MODE, b"LISTENING 2h");
        for (at, row) in ["Send the revised drawing to Priya\x1f", "Book flights for the 3rd\x1fFri", "Renew the parking permit\x1f"].iter().enumerate() {
            dashboard::update(dashboard::FIELD_TODO, at as u8, 3, 1, row.as_bytes());
        }
        shell.set_home(AppId::Dashboard, &mut apps);
        let font = std::env::var("IO_LOCAL_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSans-Regular.ttf".into());
        let backend = SoftBackend::with_font_path(Some(font.as_ref())).expect("a TrueType font");
        let mut mirror = Box::new(Mirror::new());
        let around = Around { ms: 100_000, settled: true, link: Some(1), update: false, folded: false, battery: Some(80), heat: false, dark: false };
        mirror.start(15, 10, &around).unwrap();
        Self { shell, apps, backend, canvas: vec![0; CANVAS_BUFFER_BYTES], mirror, frame: Box::new([0; FRAME_MAX]), viewer: Box::new(Viewer::new()), ms: 100_000, said: Vec::new(), sent: Vec::new() }
    }

    fn rest(&mut self, s: f32) {
        for _ in 0..(s * 60.0) as usize {
            self.shell.tick(1.0 / 60.0, &mut self.apps);
        }
    }

    fn input(&mut self, input: ShellInput) {
        self.rest(0.5);
        self.shell.handle_input(input, &mut self.apps);
        self.shell.tick(0.05, &mut self.apps);
    }

    fn say(&mut self, message: HostedMessage) {
        self.shell.on_app_payload(&AppPayload::Hosted(message), &mut self.apps);
    }

    /// Draw, and pack it to the display's 16 levels with the firmware's own code.
    fn draw(&mut self) {
        render_mono(&mut self.shell, &mut self.apps, &mut self.backend);
        pack_l8_to_gray4(self.backend.pixels(), WIDTH, &mut self.canvas, STRIDE, MARGIN_LEFT_BYTES, WIDTH, HEIGHT, DitherMode::Round);
        self.mirror.drew();
    }

    /// Send until whoever watches has all of it: how many frames and bytes that took.
    fn send(&mut self) -> (usize, usize) {
        let (mut frames, mut bytes) = (0, 0);
        let mut wire = String::new();
        loop {
            self.ms += 100;
            let picture = Picture { bytes: &self.canvas, first: MARGIN_LEFT_BYTES, stride: STRIDE, down: 0 };
            if !self.mirror.make(&mut self.frame, self.ms, picture, || false) {
                break;
            }
            frames += 1;
            let mut more = false;
            loop {
                let mut piece = [0u8; PIECE];
                let len = self.mirror.piece(&self.frame, &mut piece);
                if len == 0 {
                    break;
                }
                self.mirror.sent(len);
                bytes += len;
                wire.extend(piece[..len].iter().map(|byte| format!("{byte:02x}")));
                wire.push(' ');
                assert_ne!(self.viewer.take(&piece[..len]), Some(Seen::Lost));
                more = piece[6] & io_local_protocol::mirror::MORE != 0;
                assert!(len > PIECE_HEAD);
            }
            if !more {
                break;
            }
        }
        for y in 0..HEIGHT {
            assert!(self.viewer.rows[y] == self.canvas[y * STRIDE + MARGIN_LEFT_BYTES..][..ROW], "row {y}");
        }
        // FNV-1a of the picture, two pixels to a byte.
        let sum = self.viewer.rows.iter().flatten().fold(0x811C_9DC5u32, |sum, byte| (sum ^ *byte as u32).wrapping_mul(0x0100_0193));
        self.sent.push((wire.trim_end().into(), sum));
        (frames, bytes)
    }

    /// All of the picture, from nothing.
    fn whole(&mut self, name: &str) -> usize {
        self.draw();
        self.mirror.key();
        let (frames, bytes) = self.send();
        self.said.push((name.into(), frames, bytes));
        bytes
    }
}

fn made() -> Vec<u8> {
    let golden = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../creator/test/golden.json")).unwrap();
    let hex = golden.lines().find(|line| line.contains("\"hex\"")).unwrap().split('"').nth(3).unwrap();
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
}

#[test]
fn every_screen_arrives_as_it_was_drawn_and_in_few_bytes() {
    use ShellInput::{CrownRotate as Turn, CrownShortPress as Press};
    let mut rig = Rig::new();
    rig.rest(1.5);
    rig.whole("home");

    // Two seconds of the listening mark: small changes.
    let mut most = 0;
    for level in [60u8, 200, 90, 250, 0] {
        rig.shell.system_mut().speech_level = level;
        rig.rest(0.1);
        rig.draw();
        most = most.max(rig.send().1);
    }
    rig.said.push(("home, listening mark".into(), 1, most));
    rig.shell.system_mut().minute = 42;
    rig.rest(1.5);
    rig.draw();
    let (frames, bytes) = rig.send();
    rig.said.push(("home, the next minute".into(), frames, bytes));

    let banner = io_local_shell::own_card_toast("Priya", "Running five minutes late, start without me and I will join by phone", 8_000);
    rig.shell.on_notify_message(io_local_protocol::notify::NotifyMessage::Toast(banner));
    rig.rest(1.0);
    rig.whole("banner over home");
    rig.rest(9.0);

    // Opening the menu, at 10 a second and drawn at 60: every one of the frames is right.
    rig.draw();
    rig.send();
    rig.shell.handle_input(Press, &mut rig.apps);
    let (mut most, mut all, mut count) = (0, 0, 0);
    for step in 0..60 {
        rig.shell.tick(1.0 / 60.0, &mut rig.apps);
        if step == 20 {
            rig.shell.handle_input(Turn(1), &mut rig.apps);
        }
        rig.draw();
        if step % 6 == 5 {
            let bytes = rig.send().1;
            (most, all, count) = (most.max(bytes), all + bytes, count + (bytes > 0) as usize);
        }
    }
    rig.said.push(("menu moving, largest".into(), 1, most));
    rig.said.push(("menu moving, middling".into(), 1, all / count.max(1)));
    rig.whole("menu");

    // A hosted app.
    rig.say(HostedMessage::Catalog([HostedApp { id: 5, icon: 0, name: "One".try_into().unwrap() }].into_iter().collect()));
    rig.input(Turn(6));
    rig.input(Press);
    rig.whole("list of hosted apps");
    rig.input(Press);
    rig.rest(0.5);
    assert_eq!(rig.shell.active_app(), AppId::Hosted);
    let (session, _) = rig.apps.hosted.open_session().unwrap_or((1, 0));
    let mut buf = [0u8; 512];
    let mut w = FrameWriter::new(&mut buf).unwrap();
    for (at, text) in ["Kitchen lights", "Front door: locked", "Inside 21.4, outside 6.0"].into_iter().enumerate() {
        w.push(Op::Text { x: 60, y: 40 + 50 * at as i16, size: 22, align: Align::Left, tone: Tone::Peak, text }).unwrap();
    }
    let n = w.finish();
    rig.say(frame_part(&buf[..n], session, 1, 0).unwrap());
    rig.rest(0.3);
    rig.whole("hosted app");

    // A dashboard made in Lens.
    rig.shell.handle_input(ShellInput::CrownLongPressStart, &mut rig.apps);
    rig.rest(1.2);
    rig.shell.handle_input(ShellInput::CrownLongPressEnd, &mut rig.apps);
    rig.rest(1.0);
    assert_eq!(rig.shell.active_app(), AppId::Dashboard);
    dashboard::notified("Mail", "Building and Planning Department", "Regarding your application, two more drawings are needed.", 570);
    dashboard::notified("Messages", "Robin Vale", "I am at the north door, can you let me in?", 575);
    dashboard::made::preview(Some(&made()), 0).expect("a good layout");
    rig.rest(1.0);
    rig.whole("dashboard made in Lens");
    dashboard::made::preview(None, 0).unwrap();

    // `IO_LOCAL_MIRROR_OUT=relay/test/fixtures/mirror.json`: the first pictures and the way into the
    // menu, for the test of the relay's page. To be written again when the codes change.
    if let Ok(path) = std::env::var("IO_LOCAL_MIRROR_OUT") {
        let rows: Vec<_> = rig.sent.iter().take(14).map(|(wire, sum)| format!("  {{ \"sum\": {sum}, \"messages\": \"{wire}\" }}")).collect();
        std::fs::write(path, format!("[\n{}\n]\n", rows.join(",\n"))).unwrap();
    }

    let largest_raw = ROW * HEIGHT;
    println!("{:<26}{:>7}{:>8}{:>7}   frames a second at 25 and 57 KB/s", "screen", "frames", "bytes", "raw/");
    for (name, frames, bytes) in &rig.said {
        let fps = RATES.map(|rate| (rate / (*bytes).max(1) as f64).min(10.0));
        println!("{name:<26}{frames:>7}{bytes:>8}{:>7}   {:.1} {:.1}", largest_raw / (*bytes).max(1), fps[0], fps[1]);
        // The fullest whole screen is a sixth of its raw size.
        assert!(*bytes > 0 && *bytes < largest_raw / 5, "{name}: {bytes}");
    }

    // The mark: drawn on every screen, and nothing beside it is touched.
    rig.rest(1.0);
    rig.draw();
    let with = rig.canvas.clone();
    assert!(!rig.shell.needs_render(&rig.apps));
    rig.shell.system_mut().mirroring = false;
    assert!(rig.shell.needs_render(&rig.apps), "it goes as soon as the mirror ends");
    rig.draw();
    let mut changed = 0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = y * STRIDE + MARGIN_LEFT_BYTES + x / 2;
            if with[at] != rig.canvas[at] {
                changed += 1;
                assert!((514..540).contains(&x) && y < 24, "{x} {y}");
                assert_eq!(rig.canvas[at], 0, "nothing is under it");
            }
        }
    }
    assert!(changed > 20);
}
