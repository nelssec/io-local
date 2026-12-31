//! How long the glasses' own code takes for each page, on this computer. Not the glasses' time, but
//! the ratios between pages and between two commits hold.
//!
//! It draws with the glasses' own encoder and a letter cache that stays warm, as on the glasses. Not
//! part of the usual tests; `io-local/tools/speed_gate.sh` runs it and compares with what was saved:
//!
//! `cargo test --offline --release --target x86_64-unknown-linux-gnu -p io-local-desktop-sim --test speed -- --ignored --nocapture`
//!
//! Each line is `SPEED <name> <what> <number>`:
//! `ns` and `instructions` are for one frame (or one round of the loop, or one call); `allocations`
//! must be 0; `overflows` are pictures too long for the graphics chip's list; `words` is the length of the graphics chip's list for one eye; `redraws` and `rounds`
//! are in one minute of a page left alone, by the shell's own waits.
//!
//! One test in its own process: the dashboard's board is one for the whole program.

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use io_local_app_dashboard::{self as dashboard, View};
use io_local_app_hub::MenuTarget;
use io_local_app_music::MusicApp;
use io_local_app_nav::NavApp;
use io_local_app_prompter::desk::{self, Desk, PAGE};
use io_local_app_sdk::alarms::Alarms;
use io_local_app_sdk::clock::Clock;
use io_local_app_sdk::{AppId, DashboardView};
use io_local_desktop_sim::IoLocalAppSet;
use io_local_font::{GlyphAtlas, TtfFont};
use io_local_gpu::cmdbuf::{CommandBuffer, StereoTrack, TessConfig};
use io_local_gpu::{GPU_CMD_WORDS, GPU_GRAD_SLOTS, GPU_L8_STRIDE, GPU_VIEWPORT_H, GPU_VIEWPORT_W, Gpu25DRecorder, SurfaceDesc, TargetFormat};
use io_local_gpu_backend::{Gc265Backend, GpuMaskTextures};
use io_local_layout::link::{Info, Keep, NotKept};
use io_local_protocol::alarms::Alarm;
use io_local_protocol::{AppPayload, Follow, PrompterMessage};
use io_local_protocol::notify::{NotificationToast, NotifyAppKind, NotifyMessage};
use io_local_protocol::system::ClockSync;
use io_local_protocol::time::{Zone, civil};
use io_local_shell::{IoLocalShell, ShellInput};
use io_local_ui::{RenderBackend, StereoPainter};

/// Counts what is taken from the heap: the glasses have none.
struct Counting;
static TAKEN: AtomicU64 = AtomicU64::new(0);

// SAFETY: the system's allocator, with a count beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        TAKEN.fetch_add(1, Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

/// The processor's count of instructions this thread has run: the same from run to run, however busy
/// the computer is. Not there on every computer.
#[derive(Clone, Copy)]
struct Instructions(Option<i32>);

impl Instructions {
    fn new() -> Self {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            unsafe extern "C" {
                fn syscall(number: i64, ...) -> i64;
            }
            // `perf_event_attr`, its first 64 bytes: hardware, instructions, user space only.
            let mut attr = [0u64; 8];
            attr[0] = 64 << 32;
            attr[1] = 1;
            attr[5] = 1 << 2 | 1 << 5 | 1 << 6;
            // SAFETY: `perf_event_open` for this thread on any processor; `attr` is as long as it says.
            let file = unsafe { syscall(298, attr.as_ptr(), 0i64, -1i64, -1i64, 0i64) };
            Self((file >= 0).then_some(file as i32))
        }
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        Self(None)
    }

    fn now(&self) -> Option<u64> {
        unsafe extern "C" {
            fn read(file: i32, into: *mut core::ffi::c_void, len: usize) -> isize;
        }
        let mut count = 0u64;
        // SAFETY: eight bytes into eight bytes.
        (unsafe { read(self.0?, (&raw mut count).cast(), 8) } == 8).then_some(count)
    }
}

/// Times the parts between `begin` and `end`.
struct Meter {
    counter: Instructions,
    began: (Instant, u64, u64),
    ns: u64,
    instructions: u64,
    taken: u64,
}

impl Meter {
    fn new(counter: Instructions) -> Self {
        Self { counter, began: (Instant::now(), 0, 0), ns: 0, instructions: 0, taken: 0 }
    }

    fn begin(&mut self) {
        let (taken, count) = (TAKEN.load(Relaxed), self.counter.now().unwrap_or(0));
        self.began = (Instant::now(), count, taken);
    }

    fn end(&mut self) {
        self.ns += self.began.0.elapsed().as_nanos() as u64;
        self.instructions += self.counter.now().unwrap_or(0).saturating_sub(self.began.1);
        self.taken += TAKEN.load(Relaxed) - self.began.2;
    }
}

const SAMPLES: usize = 31;

/// The time and the alarms as the firmware's `clock::tell` finds them, before each tick and event.
fn clock(rig: &mut Rig) {
    let zone = Zone { offset_min: -300, change_utc: 1_805_007_600, after_min: -240 };
    let mut clock = Clock::UNKNOWN;
    clock.set(1_798_578_330, 0, zone, 0);
    let weekly = |minute| Alarm { on: true, days: 0b1_1111, minute, date: 0 };
    let mut alarms = Alarms::default();
    alarms.set(&[weekly(420), weekly(480), weekly(540), weekly(1_300)], clock.utc(0));
    measure("round.clock", rig, |rig, meter| {
        meter.begin();
        for at in 0..100 {
            let up = black_box(100_000 + at);
            let next = clock.utc(up).and_then(|utc| alarms.next(utc, &clock.zone)).map(|due| civil(clock.zone.local(due)));
            rig.shell.set_clock(clock.local(up), clock.ms(up));
            rig.shell.set_alarms(alarms.rings(), next.map(|due| due.hour as u16 * 60 + due.minute as u16), alarms.missed());
        }
        meter.end();
        100
    });
}

/// Runs `work` a few times unmeasured, then `SAMPLES` times; it says how many frames it drew. The
/// time is the median, the instructions are the least.
fn measure(name: &str, rig: &mut Rig, mut work: impl FnMut(&mut Rig, &mut Meter) -> u64) {
    let mut meter = Meter::new(rig.counter);
    for _ in 0..3 {
        work(rig, &mut meter);
    }
    let (mut ns, mut instructions, mut taken) = (Vec::new(), Vec::new(), 0);
    let over = rig.over;
    for _ in 0..SAMPLES {
        (meter.ns, meter.instructions, meter.taken) = (0, 0, 0);
        let frames = work(rig, &mut meter).max(1);
        ns.push(meter.ns / frames);
        instructions.push(meter.instructions / frames);
        taken = taken.max(meter.taken);
    }
    ns.sort_unstable();
    println!("SPEED {name} ns {}", ns[SAMPLES / 2]);
    if meter.counter.0.is_some() {
        println!("SPEED {name} instructions {}", instructions.iter().min().unwrap());
    }
    println!("SPEED {name} allocations {taken}");
    println!("SPEED {name} overflows {}", rig.over - over);
}

/// What the glasses draw with, kept from frame to frame.
struct Rig {
    shell: IoLocalShell,
    apps: IoLocalAppSet,
    ms: u32,
    font: &'static [u8],
    ttf: TtfFont,
    cmd_buf: Box<CommandBuffer<GPU_CMD_WORDS>>,
    ramps: Box<[[u8; 256]; GPU_GRAD_SLOTS]>,
    atlas: Box<GlyphAtlas<512, 512, 512>>,
    masks: Box<GpuMaskTextures>,
    stereo: Box<StereoTrack>,
    counter: Instructions,
    /// Pictures that did not fit the graphics chip's list.
    over: u64,
}

const FRAME_MS: u32 = 16;

impl Rig {
    fn new() -> Self {
        dashboard::reset();
        let mut apps = IoLocalAppSet::new();
        let shell = IoLocalShell::new_active(&mut apps);
        let font = std::env::var("IO_LOCAL_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSans-Regular.ttf".into());
        let font: &'static [u8] = std::fs::read(font).expect("a TrueType font").leak();
        let mut stereo = Box::new(StereoTrack::new());
        stereo.reset(true);
        let mut rig = Self {
            shell,
            apps,
            ms: 100_000,
            font,
            ttf: TtfFont::parse(font).unwrap(),
            cmd_buf: Box::new(CommandBuffer::new()),
            ramps: Box::new([[0; 256]; GPU_GRAD_SLOTS]),
            atlas: Box::new(GlyphAtlas::new()),
            masks: Box::new(GpuMaskTextures::new_populated()),
            stereo,
            counter: Instructions::new(),
            over: 0,
        };
        rig.fresh();
        rig
    }

    /// The glasses just started, with nothing from the phone, and the dashboard in front.
    fn fresh(&mut self) {
        dashboard::reset();
        self.apps = IoLocalAppSet::new();
        // As in the firmware: nothing shown until the phone sends it.
        (self.apps.nav, self.apps.music) = (NavApp::new_standby(), MusicApp::new_standby());
        self.shell = IoLocalShell::new_active(&mut self.apps);
        self.tell_time();
        let sys = self.shell.system_mut();
        sys.ble_connected = true;
        (sys.battery_left_pct, sys.battery_right_pct) = (82, 80);
        self.shell.set_home(AppId::Dashboard, &mut self.apps);
    }

    /// The time as the firmware gives it: 11:24 on a Wednesday, and on from there.
    fn tell_time(&mut self) {
        let of_day = 11 * 3600 + 24 * 60 + (self.ms - 100_000) / 1000 % 3600;
        let time = ClockSync { year: 2026, month: 10, day: 14, weekday: 3, hour: (of_day / 3600) as u8, minute: (of_day / 60 % 60) as u8, second: (of_day % 60) as u8 };
        self.shell.set_now_ms(self.ms);
        self.shell.set_clock(Some(time), (self.ms % 1000) as u16);
        self.shell.set_alarms(None, Some(420), None);
        dashboard::uptime(self.ms);
    }

    /// One round of the display's loop as far as whether to draw.
    fn round(&mut self, ms: u32) -> bool {
        self.ms += ms;
        self.tell_time();
        self.shell.tick(ms.min(300) as f32 * 1e-3, &mut self.apps);
        while self.shell.pop_outbound().is_some() {}
        self.shell.needs_render(&self.apps)
    }

    /// One eye's picture: the other is played back from the same list on the glasses.
    fn draw(&mut self) -> usize {
        self.atlas.begin_frame();
        let tess = TessConfig::for_dimensions(GPU_VIEWPORT_W as u16, GPU_VIEWPORT_H as u16);
        let target = SurfaceDesc { bus_addr: 0x2110_0000, width: GPU_VIEWPORT_W as u16, height: GPU_VIEWPORT_H as u16, stride: GPU_L8_STRIDE as u32, format: TargetFormat::L8 };
        let addrs: [u32; GPU_GRAD_SLOTS] = core::array::from_fn(|at| 0x2113_0000 + at as u32 * 0x100);
        let mut rec = Gpu25DRecorder::new(&mut self.cmd_buf, &mut self.ramps, addrs, target, tess).with_stereo_track(&mut self.stereo);
        rec.begin_frame(0.0, 0.0);
        {
            let (radial, edge) = (self.masks.radial.source_desc(0x2118_0000), self.masks.edge_fade.source_desc(0x2118_1000));
            let mut backend = Gc265Backend::new(&mut rec, &mut self.atlas, 0x2114_0000, radial, edge).with_font(&self.ttf, self.font);
            backend.clear(0);
            self.shell.render_eye(&mut StereoPainter::new(&mut backend), 1.0, &mut self.apps);
            self.over += backend.had_overflow() as u64;
        }
        let _ = rec.finish_commands();
        let words = rec.cmd_buf().len_words();
        self.shell.finish_frame(&self.apps);
        words
    }

    fn frame(&mut self) {
        self.round(FRAME_MS);
        self.draw();
    }

    /// Frames until everything stands still, one second at least.
    fn rest(&mut self) {
        for _ in 0..64 {
            self.frame();
        }
        for _ in 0..600 {
            if !self.round(FRAME_MS) {
                return;
            }
            self.draw();
        }
        panic!("{:?} never comes to rest", self.shell.active_app());
    }

    /// Keeps the display on.
    fn touch(&mut self) {
        self.shell.handle_input(ShellInput::CrownRotate(0), &mut self.apps);
    }

    fn input(&mut self, input: ShellInput) {
        if matches!(input, ShellInput::CrownRotate(_)) {
            self.shell.handle_input(ShellInput::CrownTurnBegins, &mut self.apps);
        }
        self.shell.handle_input(input, &mut self.apps);
    }

    fn open(&mut self, target: MenuTarget) {
        self.shell.system_mut().agents = true;
        self.shell.open_menu(&mut self.apps);
        self.rest();
        assert!(self.apps.hub.focus(target));
        self.rest();
        self.input(ShellInput::CrownShortPress);
        self.rest();
    }
}

/// The app menu, just opened: left alone it goes back to the dashboard.
fn menu(rig: &mut Rig) {
    rig.shell.open_menu(&mut rig.apps);
    rig.rest();
    measure("rest.menu", rig, |rig, meter| {
        rig.touch();
        rig.shell.open_menu(&mut rig.apps);
        rig.rest();
        meter.begin();
        for _ in 0..64 {
            rig.round(FRAME_MS);
        }
        meter.end();
        64
    });
    measure("frame.menu", rig, |rig, meter| {
        rig.touch();
        rig.shell.open_menu(&mut rig.apps);
        rig.rest();
        meter.begin();
        for _ in 0..16 {
            rig.frame();
        }
        meter.end();
        16
    });
    println!("SPEED frame.menu words {}", rig.draw());
}

/// A page left alone, drawn again and again, and for a minute by the shell's own waits.
fn page(name: &str, rig: &mut Rig) {
    rig.touch();
    rig.rest();
    measure(&format!("rest.{name}"), rig, |rig, meter| {
        rig.touch();
        meter.begin();
        for _ in 0..64 {
            rig.round(FRAME_MS);
        }
        meter.end();
        64
    });
    measure(&format!("frame.{name}"), rig, |rig, meter| {
        rig.touch();
        meter.begin();
        for _ in 0..16 {
            rig.frame();
        }
        meter.end();
        16
    });
    println!("SPEED frame.{name} words {}", rig.draw());
    rig.rest();
    // From the half minute on, so that the clock's minute turns once in it, whatever was measured before.
    while rig.ms / 1000 % 60 != 30 {
        rig.touch();
        rig.frame();
    }
    let ends = rig.ms + 60_000;
    let (mut rounds, mut redraws) = (0, 0);
    while rig.ms < ends {
        rig.touch();
        let wait = rig.shell.recommended_sleep_ms().max(FRAME_MS);
        rounds += 1;
        if rig.round(wait) {
            redraws += 1;
            rig.draw();
        }
    }
    println!("SPEED rest.{name} rounds {rounds}");
    println!("SPEED rest.{name} redraws {redraws}");
}

/// `input`, then the next `frames` frames; `back` puts things as they were.
fn after(name: &str, rig: &mut Rig, frames: u64, mut input: impl FnMut(&mut Rig), mut back: impl FnMut(&mut Rig)) {
    rig.rest();
    measure(name, rig, |rig, meter| {
        meter.begin();
        input(rig);
        for _ in 0..frames {
            rig.frame();
        }
        meter.end();
        back(rig);
        rig.touch();
        rig.rest();
        frames
    });
}

fn busy() {
    use dashboard::*;
    update_feed(FIELD_WEATHER, "72\u{b0}F Heavy rain".as_bytes());
    update_feed(FIELD_RAIN, b"684 999999999999");
    update_feed(FIELD_MODE, b"LISTENING");
    update_feed(FIELD_TALLY, "4 to do \u{b7} 2 agents \u{b7} 3 meetings today".as_bytes());
    update_feed(FIELD_NEXT_EVENT, b"Quarterly planning with the whole extension team in the large room at 11:30");
    update_feed(FIELD_NEXT_REMINDER, "Next: Pick up the prescription before the pharmacy closes \u{b7} Tue, 11:04 AM".as_bytes());
    update_feed(FIELD_AGENDA, b"690 750 - Quarterly planning with the whole extension team\n840 900 - Structural engineer about the rear wall and the lintel\n990 1020 - Walk-through with the neighbours");
    for index in 0..MAX_TODOS {
        let todo = format!("Number {index}: compare the three quotes for the kitchen window frames and write back\x1fFri {index}");
        update(FIELD_TODO, index as u8, MAX_TODOS as u8, 1, todo.as_bytes());
    }
    for (index, agent) in ["blocked\x1fRelease build: wait for the approval", "working\x1fAtlas: refactor the parser"].iter().enumerate() {
        update(FIELD_AGENT, index as u8, 2, 5, agent.as_bytes());
    }
    for seq in 1..=48u32 {
        let line = format!("{seq}\x1fh\x1f{}\x1fso what I would say about number {seq} is that nobody has asked the people who live there yet", 41_000 + seq);
        update_feed(FIELD_LIVE, line.as_bytes());
    }
}

fn notices() {
    for at in 0..20 {
        dashboard::notified("Neighbourhood", &format!("Marguerite Oakenfield {at}"), "The street is closed from Monday to Friday next week for the new water main, so please move all cars.", 600 + at);
    }
}

fn banner(rig: &mut Rig) {
    let (mut sender, mut preview) = (heapless::String::new(), heapless::String::new());
    sender.push_str("Marguerite Oakenfield").unwrap();
    preview.push_str("The street is closed from Monday to Friday next week for the new water main").unwrap();
    rig.shell.on_notify_message(NotifyMessage::Toast(NotificationToast { id: 7, app: NotifyAppKind::Calendar, ttl_ms: 60_000, sender, preview, icon_16x16: None }));
}

/// A message opened by a turn on its banner, and the ready replies to it.
fn reply(rig: &mut Rig) {
    use io_local_bt::ancs::{PhoneAlert, PhoneNotification};
    let words = "The street is closed from Monday to Friday next week for the new water main, so please move all cars.";
    let one = PhoneNotification {
        uid: 9,
        category: 4,
        app: "com.apple.MobileSMS".try_into().unwrap(),
        title: "Marguerite Oakenfield".try_into().unwrap(),
        message: words.try_into().unwrap(),
        negative: "Clear".try_into().unwrap(),
        ..Default::default()
    };
    rig.shell.system_mut().ble_connected = true;
    dashboard::update(dashboard::FIELD_NOTIFY_APP, 0, 1, 1, b"com.apple.MobileSMS\x1fMessages");
    rig.shell.on_notify_message(dashboard::phone_alert(&PhoneAlert::New(one)).unwrap());
    rig.frame();
    // As many turns as the message is long, and one to open it.
    while rig.shell.toast().is_presenting() {
        rig.input(ShellInput::CrownRotate(9));
        rig.frame();
    }
    assert_eq!(rig.apps.dashboard().view(), View::Notice);
    page("notice", rig);
    rig.input(ShellInput::CrownRotate(-9));
    rig.input(ShellInput::CrownRotate(1));
    rig.input(ShellInput::CrownShortPress);
    let long = "I will be there in ten to fifteen minutes";
    dashboard::update_feed(dashboard::FIELD_REPLIES, format!("1\x1f{0}\x1f{0}\x1f{0}", &long[..40]).as_bytes());
    page("reply", rig);
    let rows = |rig: &Rig| rig.apps.dashboard().compose(rig.shell.system(), &|text: &str| text.len() as f32).lines.len();
    assert_eq!(rows(rig), 5, "the menu is not open");
    after("turn.reply", rig, 20, |rig| rig.input(ShellInput::CrownRotate(1)), |rig| rig.input(ShellInput::CrownRotate(-1)));
}

/// The dashboard made in Lens with the most widgets, of the examples the phone's tests use.
fn made() -> Vec<u8> {
    include_str!("../../../../../creator/test/golden.json")
        .lines()
        .filter(|line| line.contains("\"hex\""))
        .map(|line| {
            let hex = line.split('"').nth(3).unwrap();
            (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect::<Vec<u8>>()
        })
        .max_by_key(Vec::len)
        .unwrap()
}

/// The storage the scripts are in.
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

/// The teleprompter with a script of ten minutes open in the middle.
fn prompter(rig: &mut Rig) {
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let text = "Good evening, and thank you all for coming out on a night like this one, wherever you came from. ".repeat(100);
    let mut begin = vec![1, 7, desk::BEGIN, 1, 0];
    begin.extend((text.len() as u16).to_le_bytes());
    begin.extend(desk::crc(0, text.as_bytes()).to_le_bytes());
    begin.extend(b"Talk");
    desk.take(&begin).unwrap();
    // A quarter of a stored page each, so that none lies in two.
    for (at, piece) in text.as_bytes().chunks(PAGE / 4).enumerate() {
        let mut part = vec![1, 7, desk::PART, 1];
        part.extend(((at * PAGE / 4) as u16).to_le_bytes());
        part.extend(piece);
        assert_eq!(desk.take(&part), Ok(None));
        while desk.waits() {
            desk.work(&mut table).unwrap();
        }
    }
    rig.apps.prompter.look(&mut desk);
    rig.open(MenuTarget::App(AppId::Prompter));
    page("prompter-list", rig);
    rig.input(ShellInput::CrownShortPress);
    while rig.apps.prompter.loads() {
        rig.apps.prompter.load(&desk, &mut table);
    }
    rig.input(ShellInput::CrownRotate(150));
    page("prompter", rig);
    after("turn.prompter", rig, 20, |rig| rig.input(ShellInput::CrownRotate(1)), |_| {});
    // Scrolling by itself: never at rest, so not by `page`.
    rig.input(ShellInput::CrownShortPress);
    measure("frame.prompter-scrolls", rig, |rig, meter| {
        meter.begin();
        for _ in 0..16 {
            rig.frame();
        }
        meter.end();
        16
    });
    assert!(rig.apps.prompter.running());
    // Along with the wearer's voice, a word twice a second; and one line at a time.
    for (name, lines) in [("prompter-follows", false), ("prompter-line", true)] {
        let say = |rig: &mut Rig, how, word| {
            let message = PrompterMessage::Follow { slot: 1, how, lines, word, pace: 130 };
            rig.shell.on_app_payload(&AppPayload::Prompter(message), &mut rig.apps);
        };
        say(rig, Follow::Begin, 0);
        say(rig, Follow::Hears, 900);
        page(name, rig);
        after(&format!("word.{name}"), rig, 32, |rig| say(rig, Follow::Hears, 910), |rig| say(rig, Follow::Hears, 900));
        assert!(rig.apps.prompter.following().is_some());
    }
}

/// The Navigation page on a route through a full town, in each of its looks, with its menu and a list of places.
fn navigation(rig: &mut Rig) {
    use dashboard::{FIELD_NAV, FIELD_NAV_AHEAD, FIELD_NAV_MARKS, FIELD_NAV_NEAR, FIELD_NAV_POSE, FIELD_NAV_ROAD, FIELD_NAV_ROUTE, update_feed};
    rig.open(MenuTarget::App(AppId::Nav));
    for street in 0..60u8 {
        let road: String = (0..8).map(|point| format!("{:02x}{:02x}", 20 + point * 30, 10 + u32::from(street) * 4 + point % 2)).collect();
        dashboard::update(FIELD_NAV_ROAD, street, 60, 1, format!("{}{road}", street % 4).as_bytes());
    }
    update_feed(FIELD_NAV_POSE, b"80807f00");
    let route: String = (0..40).map(|point| format!("{:02x}{:02x}", 128 + point / 8 * 6, 128 + point * 3)).collect();
    update_feed(FIELD_NAV_ROUTE, route.as_bytes());
    update_feed(FIELD_NAV_MARKS, b"f8c84f5a7ah9878t6a70t6b71");
    update_feed(FIELD_NAV_AHEAD, b"r3 300 ft\x1fl1 1000 ft");
    update_feed(FIELD_NAV, b"670 ft\x1fTurn right onto Oak Ave\x1f2.7 mi - 8 min - ETA 9:49 AM\x1fleft\x1fto City Library\x1fright\x1f\x1fd42 mph\x1f\x1ftr");
    let choose = |rig: &mut Rig, row: &str| {
        rig.input(ShellInput::CrownShortPress);
        rig.rest();
        let at = rig.apps.nav.menu_rows().iter().position(|words| *words == row).unwrap();
        (0..at).for_each(|_| rig.input(ShellInput::CrownRotate(1)));
        rig.input(ShellInput::CrownShortPress);
        rig.rest();
    };
    rig.rest();
    page("nav-map", rig);
    after("turn.nav-map", rig, 20, |rig| rig.input(ShellInput::CrownRotate(-1)), |rig| rig.input(ShellInput::CrownRotate(1)));
    choose(rig, "Road ahead");
    page("nav-road", rig);
    choose(rig, "Speed and bends");
    page("nav-speed", rig);
    rig.input(ShellInput::CrownShortPress);
    page("nav-menu", rig);
    rig.input(ShellInput::CrownShortPress);
    update_feed(FIELD_NAV_NEAR, b"petrol\x1f0.4 mi Shell\x1f0.7 mi Chevron\x1f1.2 mi Costco Gas\x1f1.9 mi 76\x1f2.3 mi Arco\x1f3.1 mi Space Age Fuel");
    page("nav-places", rig);
}

/// The middle of a town: the Navigation page with no route, the page and the driving screen with one.
fn maps(rig: &mut Rig) {
    let mut roads = vec![String::from("00068ff74"), String::from("1960096789ca0beff")];
    for at in (20..=212).step_by(12) {
        roads.push(format!("2{at:02x}14{at:02x}e6"));
        roads.push(format!("314{at:02x}e6{at:02x}"));
    }
    for (at, road) in roads.iter().enumerate() {
        dashboard::update(dashboard::FIELD_NAV_ROAD, at as u8, roads.len() as u8, 1, road.as_bytes());
    }
    dashboard::update_feed(dashboard::FIELD_NAV_POSE, b"80745a5a");
    dashboard::update_feed(dashboard::FIELD_NAV, b"d42 mph\x1fOld Market St\x1f\x1f\x1f\x1fmap");
    rig.open(MenuTarget::App(AppId::Nav));
    page("map", rig);
    dashboard::update_feed(dashboard::FIELD_NAV_ROUTE, b"8074a074a0a0d0a0");
    dashboard::update_feed(dashboard::FIELD_NAV, b"670 ft\x1fTurn left onto Main St\x1f2.7 mi - 8 min\x1fright onto Oak Ave\x1fto City Library\x1fleft\x1f\x1fd42 mph");
    page("map-route", rig);
    rig.shell.set_home(AppId::Dashboard, &mut rig.apps);
    page("driving", rig);
}

#[test]
#[ignore = "a benchmark: see the top of this file"]
fn how_long_each_page_takes() {
    let mut rig = Rig::new();
    let rig = &mut rig;
    clock(rig);
    page("dashboard-empty", rig);
    busy();
    page("dashboard", rig);
    after("turn.dashboard", rig, 20, |rig| rig.input(ShellInput::CrownRotate(1)), |rig| {
        rig.input(ShellInput::CrownRotate(-1));
    });

    let targets = [
        ("nav", MenuTarget::App(AppId::Nav)),
        ("apps", MenuTarget::App(AppId::Hosted)),
        ("settings", MenuTarget::App(AppId::Settings)),
        ("todos", MenuTarget::View(DashboardView::Todos)),
        ("live", MenuTarget::View(DashboardView::Live)),
        ("agents", MenuTarget::View(DashboardView::Agents)),
        ("day", MenuTarget::View(DashboardView::Day)),
        ("ask", MenuTarget::View(DashboardView::Ask)),
        ("translate", MenuTarget::View(DashboardView::Translate)),
    ];
    for (name, target) in targets {
        // Told again, so that nothing grows old while it is measured.
        busy();
        rig.open(target);
        page(name, rig);
    }
    menu(rig);
    after("turn.menu", rig, 20, |rig| rig.input(ShellInput::CrownRotate(1)), |rig| rig.shell.open_menu(&mut rig.apps));
    rig.shell.open_menu(&mut rig.apps);
    rig.rest();
    for (name, target) in targets.into_iter().chain([("prompter", MenuTarget::App(AppId::Prompter)), ("dashboard", MenuTarget::App(AppId::Dashboard))]) {
        assert!(rig.apps.hub.focus(target));
        after(&format!("open.{name}"), rig, 20, |rig| rig.input(ShellInput::CrownShortPress), |rig| {
            rig.shell.open_menu(&mut rig.apps);
            rig.rest();
            assert!(rig.apps.hub.focus(target));
        });
    }

    rig.open(MenuTarget::App(AppId::Dashboard));
    after("banner.arrives", rig, 30, banner, |rig| rig.input(ShellInput::NodConfirm));

    rig.fresh();
    notices();
    rig.rest();
    rig.input(ShellInput::CrownRotate(1));
    rig.rest();
    rig.input(ShellInput::CrownShortPress);
    rig.rest();
    assert_eq!(rig.apps.dashboard().view(), View::Notices);
    page("notices", rig);
    after("turn.notices", rig, 20, |rig| rig.input(ShellInput::CrownRotate(1)), |_| {});

    rig.fresh();
    reply(rig);

    rig.fresh();
    busy();
    dashboard::made::choose(Some(&made())).unwrap();
    page("made", rig);
    dashboard::made::choose(None).unwrap();

    rig.fresh();
    maps(rig);

    rig.fresh();
    prompter(rig);

    rig.fresh();
    navigation(rig);
}
