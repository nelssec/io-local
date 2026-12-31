//! The glasses' graphics chip takes a list of commands with room for 12,288 words for one eye.
//! What does not fit is left out, so nothing the glasses show may come to that.
//!
//! One test in its own process: the dashboard's board is one for the whole program.

use io_local_app_dashboard as dashboard;
use io_local_app_sdk::AppId;
use io_local_desktop_sim::IoLocalAppSet;
use io_local_font::{GlyphAtlas, TtfFont};
use io_local_gpu::cmdbuf::{CommandBuffer, StereoTrack, TessConfig};
use io_local_gpu::{GPU_CMD_WORDS, GPU_GRAD_SLOTS, GPU_L8_STRIDE, GPU_VIEWPORT_H, GPU_VIEWPORT_W, Gpu25DRecorder, SurfaceDesc, TargetFormat};
use io_local_gpu_backend::{Gc265Backend, GpuMaskTextures};
use io_local_protocol::notify::{NotificationToast, NotifyAppKind, NotifyMessage};
use io_local_shell::{IoLocalShell, ShellInput};
use io_local_ui::StereoPainter;

struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    ms: u32,
    font: Vec<u8>,
}

impl Rig {
    fn new() -> Self {
        dashboard::reset();
        let mut apps = IoLocalAppSet::new();
        let mut shell = IoLocalShell::new_active(&mut apps);
        shell.set_now_ms(10_000);
        let sys = shell.system_mut();
        (sys.ble_connected, sys.hour, sys.minute) = (true, 11, 24);
        (sys.month, sys.day, sys.weekday) = (10, 14, 2);
        (sys.battery_left_pct, sys.battery_right_pct) = (12, 12);
        // With the mirror's mark, which is drawn over everything.
        sys.mirroring = true;
        shell.set_home(AppId::Dashboard, &mut apps);
        let font = std::env::var("IO_LOCAL_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSans-Regular.ttf".into());
        Self { shell, apps, ms: 10_000, font: std::fs::read(font).expect("a TrueType font") }
    }

    /// `ms` go by, a frame drawn every 20 of them for both eyes. The most words an eye took,
    /// and how many of the frames did not fit.
    fn go(&mut self, ms: u32) -> (usize, u32) {
        let (mut most, mut over) = (0, 0);
        for _ in 0..ms / 20 {
            self.ms += 20;
            self.shell.set_now_ms(self.ms);
            self.shell.tick(0.02, &mut self.apps);
            let _ = self.shell.drain_outbound();
            let mut full = false;
            for eye in [1.0, -1.0] {
                let (words, overflow) = self.draw(eye);
                most = most.max(words);
                full |= overflow;
            }
            over += full as u32;
            self.shell.finish_frame(&self.apps);
        }
        (most, over)
    }

    fn draw(&mut self, eye: f32) -> (usize, bool) {
        let ttf = TtfFont::parse(self.font.as_slice()).unwrap();
        let mut cmd_buf = Box::new(CommandBuffer::<GPU_CMD_WORDS>::new());
        let mut ramps = [[0u8; 256]; GPU_GRAD_SLOTS];
        let mut atlas = Box::new(GlyphAtlas::<512, 512, 512>::new());
        let masks = Box::new(GpuMaskTextures::new_populated());
        let mut stereo = StereoTrack::new();
        stereo.reset(true);
        let tess = TessConfig::for_dimensions(GPU_VIEWPORT_W as u16, GPU_VIEWPORT_H as u16);
        let target = SurfaceDesc { bus_addr: 0x2110_0000, width: GPU_VIEWPORT_W as u16, height: GPU_VIEWPORT_H as u16, stride: GPU_L8_STRIDE as u32, format: TargetFormat::L8 };
        let addrs: [u32; GPU_GRAD_SLOTS] = core::array::from_fn(|at| 0x2113_0000 + at as u32 * 0x100);
        let mut rec = Gpu25DRecorder::new(&mut cmd_buf, &mut ramps, addrs, target, tess).with_stereo_track(&mut stereo);
        rec.begin_frame(0.0, 0.0);
        let overflow = {
            let mut backend = Gc265Backend::new(&mut rec, &mut atlas, 0x2114_0000, masks.radial.source_desc(0x2118_0000), masks.edge_fade.source_desc(0x2118_1000)).with_font(&ttf, self.font.as_slice());
            io_local_ui::RenderBackend::clear(&mut backend, 0);
            self.shell.render_eye(&mut StereoPainter::new(&mut backend), eye, &mut self.apps);
            backend.had_overflow()
        };
        let _ = rec.finish_commands();
        (rec.cmd_buf().len_words(), overflow)
    }
}

fn busy() {
    use dashboard::*;
    update_feed(FIELD_WEATHER, "102\u{b0}F Heavy rain".as_bytes());
    update_feed(FIELD_RAIN, b"684 999999999999");
    update_feed(FIELD_MODE, b"LISTENING");
    update_feed(FIELD_NEXT_REMINDER, "Next: Pick up the prescription before the pharmacy closes \u{b7} Tue, 11:04 AM".as_bytes());
    update_feed(FIELD_AGENDA, b"690 750 - Quarterly planning with the whole extension team\n840 900 - Structural engineer about the rear wall and the lintel\n990 1020 - Walk-through with the neighbours");
    for (index, todo) in ["Compare the three quotes for the kitchen window frames\x1foverdue 2h", "Write to the council about the parking permit renewal\x1ftmrw", "Send the revised drawing\x1f", "Book the van for Friday\x1f"].iter().enumerate() {
        update(FIELD_TODO, index as u8, 4, 1, todo.as_bytes());
    }
    for (index, agent) in ["blocked\x1fRelease build: wait for the approval", "working\x1fAtlas: refactor the parser"].iter().enumerate() {
        update(FIELD_AGENT, index as u8, 2, 5, agent.as_bytes());
    }
    update_feed(FIELD_TIMERS, b"41040\x1f41340 Slow roast");
    for at in 0..8 {
        notified("Neighbourhood", "Marguerite Oakenfield-Thornbury", "The street is closed from Monday", 600 + at);
    }
}

#[test]
fn nothing_shown_has_more_commands_than_there_is_room_for() {
    let mut rig = Rig::new();
    busy();
    let golden = include_str!("../../../../../creator/test/golden.json");
    let made: Vec<Vec<u8>> = golden
        .lines()
        .filter(|line| line.contains("\"hex\""))
        .map(|line| {
            let hex = line.split('"').nth(3).unwrap();
            (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()
        })
        .collect();
    let mut bad = Vec::new();
    for home in std::iter::once(None).chain(made.iter().map(|bytes| Some(bytes.as_slice()))) {
        dashboard::made::choose(home).unwrap();
        let name = dashboard::made::name();
        let mut check = |what: &str, (words, over): (usize, u32)| {
            println!("{name:>16} {what}: {words} words, {over} frames over");
            if over > 0 {
                bad.push(format!("{name} {what}"));
            }
        };
        check("home", rig.go(1_500));
let (mut sender, mut preview) = (heapless::String::new(), heapless::String::new());
        sender.push_str("Marguerite Oakenfield of the council").unwrap();
        for piece in "The street is closed from Monday to Friday next week for the new water main, so please move all cars to the car park behind the hall before Sunday evening.".chars() {
            let _ = preview.push(piece);
        }
        rig.shell.on_notify_message(NotifyMessage::Toast(NotificationToast { id: 7, app: NotifyAppKind::Calendar, ttl_ms: 5_000, sender, preview, icon_16x16: None }));
        check("a banner over it", rig.go(1_000));
        rig.go(8_000);
        rig.shell.handle_input(ShellInput::CrownLongPressStart, &mut rig.apps);
        check("a long press", rig.go(500));
        rig.shell.handle_input(ShellInput::CrownLongPressEnd, &mut rig.apps);
        rig.go(1_000);
        rig.shell.open_menu(&mut rig.apps);
        check("opening the menu", rig.go(1_500));
        rig.shell.open_settings(&mut rig.apps);
        check("opening the settings", rig.go(1_500));
        rig.shell.sleep_immediate();
        rig.shell.wake_to_active(&mut rig.apps);
        check("woken", rig.go(1_500));
    }
    // The teleprompter, on a page of the densest writing it can hold, with a banner over it and gliding.
    use io_local_app_prompter::desk::{self, Desk, PAGE};
    use io_local_layout::link::{Info, Keep, NotKept};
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
    dashboard::made::choose(None).unwrap();
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let text = "fitting little tiling, still filling; it is in his filing: ".repeat(20);
    for slot in 0..8u8 {
        let mut begin = vec![1, 7, desk::BEGIN, 1, 0];
        begin.extend((text.len() as u16).to_le_bytes());
        begin.extend(desk::crc(0, text.as_bytes()).to_le_bytes());
        begin.extend(format!("A long name for a script number {slot}").as_bytes());
        desk.take(&begin).unwrap();
        for (at, piece) in text.as_bytes().chunks(400).enumerate() {
            let mut part = vec![1, 7, desk::PART, 1];
            part.extend((at as u16 * 400).to_le_bytes());
            part.extend(piece);
            desk.take(&part).unwrap();
        }
        while desk.waits() {
            desk.work(&mut table).unwrap();
        }
    }
    rig.apps.prompter.look(&mut desk);
    rig.shell.open_menu(&mut rig.apps);
    rig.go(500);
    for input in [ShellInput::CrownRotate(-3), ShellInput::CrownShortPress] {
        rig.shell.handle_input(input, &mut rig.apps);
    }
    rig.go(500);
    assert_eq!(rig.shell.active_app(), AppId::Prompter);
    let check = |what: &str, (words, over): (usize, u32)| {
        println!("teleprompter {what}: {words} words, {over} frames over");
        assert_eq!(over, 0, "{what}");
        words
    };
    check("list", rig.go(1_000));
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.apps.prompter.load(&desk, &mut table);
    rig.shell.handle_input(ShellInput::CrownRotate(3), &mut rig.apps);
    let page = check("page", rig.go(1_000));
    assert!(page <= 6_500 + 600, "more than the shell sets aside for it: {page}");
    rig.shell.handle_input(ShellInput::CrownShortPress, &mut rig.apps);
    rig.shell.handle_input(ShellInput::CrownRotate(1), &mut rig.apps);
    check("scrolling", rig.go(2_000));
    let (mut sender, mut preview) = (heapless::String::new(), heapless::String::new());
    sender.push_str("Marguerite Oakenfield of the council").unwrap();
    preview.push_str("The street is closed from Monday to Friday next week for the new water main").unwrap();
    rig.shell.on_notify_message(NotifyMessage::Toast(NotificationToast { id: 8, app: NotifyAppKind::Calendar, ttl_ms: 5_000, sender, preview, icon_16x16: None }));
    check("under a banner", rig.go(1_500));
    assert!(bad.is_empty(), "{bad:#?}");
}
