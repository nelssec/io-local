use std::boxed::Box;
use std::format;
use std::vec::Vec as List;

use io_local_font::{GlyphAtlas, TtfFont};
use io_local_gpu::cmdbuf::{CommandBuffer, StereoTrack, TessConfig};
use io_local_gpu::{GPU_CMD_WORDS, GPU_GRAD_SLOTS, GPU_L8_STRIDE, GPU_VIEWPORT_H, GPU_VIEWPORT_W, Gpu25DRecorder, SurfaceDesc, TargetFormat};
use io_local_gpu_backend::{Gc265Backend, GpuMaskTextures};

use super::*;

pub(crate) fn font() -> List<u8> {
    let path = std::env::var("IO_LOCAL_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/noto/NotoSans-Regular.ttf".into());
    std::fs::read(path).expect("a TrueType font")
}

/// Runs `f` with the glasses' own encoder, `taken` words of whose list are spoken for. Returns
/// the words `f` took and whether something did not fit.
pub(crate) fn encoded(taken: usize, f: impl FnOnce(&mut StereoPainter<'_, Gc265Backend<'_, '_, [u8], 512, 512, 512, GPU_CMD_WORDS>>)) -> (usize, bool) {
    let font = font();
    let ttf = TtfFont::parse(font.as_slice()).unwrap();
    let mut cmd_buf = Box::new(CommandBuffer::<GPU_CMD_WORDS>::new());
    let mut ramps = [[0u8; 256]; GPU_GRAD_SLOTS];
    let mut atlas = Box::new(GlyphAtlas::<512, 512, 512>::new());
    let masks = Box::new(GpuMaskTextures::new_populated());
    let mut stereo = StereoTrack::new();
    stereo.reset(true);
    let tess = TessConfig::for_dimensions(GPU_VIEWPORT_W as u16, GPU_VIEWPORT_H as u16);
    let target = SurfaceDesc { bus_addr: 0x2110_0000, width: GPU_VIEWPORT_W as u16, height: GPU_VIEWPORT_H as u16, stride: GPU_L8_STRIDE as u32, format: TargetFormat::L8 };
    let addrs: [u32; GPU_GRAD_SLOTS] = core::array::from_fn(|i| 0x2113_0000 + (i as u32) * 0x100);
    let mut rec = Gpu25DRecorder::new(&mut cmd_buf, &mut ramps, addrs, target, tess).with_stereo_track(&mut stereo);
    rec.begin_frame(0.0, 0.0);
    let mut backend = Gc265Backend::new(&mut rec, &mut atlas, 0x2114_0000, masks.radial.source_desc(0x2118_0000), masks.edge_fade.source_desc(0x2118_1000)).with_font(&ttf, font.as_slice());
    backend.clear(0);
    let mut painter = StereoPainter::new(&mut backend);
    let whole = painter.backend().room_words().unwrap();
    while whole - painter.backend().room_words().unwrap() < taken {
        painter.fill_circle(10.0, 10.0, 2.0, 1, 255);
    }
    let before = painter.backend().room_words().unwrap();
    f(&mut painter);
    (before - painter.backend().room_words().unwrap(), backend.had_overflow())
}

#[test]
fn what_a_thing_costs_is_never_guessed_too_low() {
    for (name, op) in [
        ("text", Op::Text { x: 56, row: 40, size: 19, tone: 187, words: "The quick brown fox, 0123" }),
        ("bar", Op::Bar { x: 56, y: 40, w: 300, h: 2, tone: 68 }),
        ("line", Op::Line { from: (560, 400), to: (700, 500), w: 40, tone: 187 }),
        ("dot", Op::Circle { x: 600, y: 600, r: 45, w: 0, tone: 187 }),
        ("ring", Op::Circle { x: 600, y: 600, r: 600, w: 30, tone: 187 }),
        ("small ring", Op::Circle { x: 600, y: 600, r: 20, w: 16, tone: 187 }),
        ("arc", Op::Arc { x: 600, y: 600, r: 580, from: -90, sweep: 300, w: 30, tone: 187 }),
        ("numerals", Op::Numerals { x: 56, y: 20, h: 44, tone: 187, words: "12:345678" }),
        ("numerals", Op::Numerals { x: 56, y: 20, h: 120, tone: 187, words: "-90" }),
    ] {
        let (words, _) = encoded(0, |painter| draw(painter, &op));
        std::eprintln!("{name}: {words}, taken for {}", cost(&op));
        assert!(words <= cost(&op), "{name} takes {words}, not {}", cost(&op));
    }
    let (words, _) = encoded(0, |painter| painter.fill_rect(RectF::new(20.0, 20.0, 20.0, 20.0), 0.0, 0, 255));
    assert!(words <= CLEAR_WORDS);
    let (words, _) = encoded(0, |painter| brackets(painter, 50.0, 100.0, 490.0, 126.0));
    assert!(words <= BRACKET_WORDS, "{words}");
    for glyph in Glyph::ALL {
        let op = Op::Icon { glyph, x: 1000, y: 1000, size: 62, tone: 187 };
        let (words, _) = encoded(0, |painter| draw(painter, &op));
        std::eprintln!("{glyph:?}: {words}, taken for {}", cost(&op));
        assert!(words <= cost(&op), "{glyph:?} takes {words}, not {}", cost(&op));
    }
}

use crate::tests::{Glasses, rows};
use crate::*;

/// The layouts the creator and the glasses are both held against, by name.
fn golden() -> List<(std::string::String, List<u8>)> {
    let mut name = std::string::String::new();
    let mut out = List::new();
    for line in include_str!("../../../../../../../creator/test/golden.json").lines() {
        if line.starts_with(" \"") {
            name = line.split('"').nth(1).unwrap().into();
        }
        if line.contains("\"hex\"") {
            let hex = line.split('"').nth(3).unwrap();
            out.push((name.clone(), (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap()).collect()));
        }
    }
    out
}

fn template(name: &str) -> List<u8> {
    golden().into_iter().find(|one| one.0 == name).expect(name).1
}

fn busy(glasses: &mut Glasses) {
    (glasses.sys.hour, glasses.sys.minute, glasses.sys.month, glasses.sys.day, glasses.sys.weekday) = (11, 24, 10, 14, 2);
    update_feed(FIELD_MODE, b"LISTENING");
    update_feed(FIELD_WEATHER, "55\u{b0}F Rain".as_bytes());
    update_feed(FIELD_AGENDA, b"690 750 - Design review\n840 900 - Supplier call\n990 1020 - Walk-through");
    rows(FIELD_TODO, 1, &["Send the revised drawing\x1foverdue 2h", "Book the van for Friday\x1f", "Order sample tiles\x1f"]);
    rows(FIELD_AGENT, 5, &["blocked\x1fBuild: release 14", "working\x1fAtlas: refactor the parser"]);
    for at in 0..5 {
        notified("Messages", "Robin Vale", "I am at the north door", 660 + at);
    }
}

fn hash(glasses: &Glasses) -> u64 {
    let mut hasher = StateHasher::new();
    glasses.app.state_hash(&mut hasher);
    hasher.finish()
}

/// Draws the app through the glasses' own encoder: the words it took, and if all fitted.
fn frame(glasses: &mut Glasses) -> (usize, bool) {
    let mut hits = HitTable::<32>::new();
    encoded(0, |painter| glasses.app.render(painter, &glasses.sys, &mut glasses.anim, &mut hits))
}

#[test]
fn a_frame_is_wanted_only_when_something_shown_changes_and_only_that_is_laid_out() {
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    choose(Some(&template("focus-list"))).unwrap();
    glasses.rest(100);
    frame(&mut glasses);
    let (first, laid) = (hash(&glasses), counts().0);
    assert!(laid > 4);
    for _ in 0..50 {
        glasses.rest(200);
        assert!(!glasses.app.capabilities().continuous_render);
    }
    assert_eq!(hash(&glasses), first, "ten seconds in which nothing changed");
    frame(&mut glasses);
    assert_eq!(counts().0, laid, "drawn again, nothing is laid out again");

    // Something on the board changes that no widget shows.
    update_feed(FIELD_LAST_ANSWER, b"Forty-two");
    glasses.rest(200);
    assert_eq!(hash(&glasses), first);

    // One widget's words change.
    update_feed(FIELD_WEATHER, "56\u{b0}F Rain".as_bytes());
    glasses.rest(200);
    assert_ne!(hash(&glasses), first);
    frame(&mut glasses);
    assert_eq!(counts().0, laid + 1);
}

#[test]
fn the_crown_goes_down_the_rows_a_press_ticks_one_off_and_another_has_it_back() {
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    choose(Some(&template("todo-first"))).unwrap();
    glasses.rest(100);
    let hits = hits(0, &glasses.sys, None);
    let ticks = hits.iter().position(|hit| hit.2.act == Act::Tick(0)).expect("a to-do that can be ticked off");
    for _ in 0..=ticks {
        glasses.down();
    }
    let before = hash(&glasses);
    glasses.press();
    glasses.rest(100);
    assert_eq!(glasses.app.struck(), Some("Send the revised drawing"));
    assert_ne!(hash(&glasses), before, "it is struck through");
    assert!(!glasses.app.capabilities().continuous_render);
    assert!(glasses.app.look_in_ms().is_some_and(|ms| ms <= UNDO));
    glasses.press();
    glasses.rest(100);
    assert_eq!(glasses.app.struck(), None, "had back");

    // Past the last row, with a new turn, is the app menu's list; up from the first lets go.
    for _ in 0..hits.len() {
        assert_eq!(glasses.app.view(), View::Glance);
        glasses.down();
    }
    assert_eq!(glasses.app.view(), View::Glance);
    glasses.down();
    assert_ne!(glasses.app.view(), View::Glance);
}

const UNDO: u32 = crate::focus::UNDO_MS;

#[test]
fn every_press_action_leads_somewhere_and_nothing_chosen_is_the_app_menu() {
    for (name, bytes) in golden() {
        let mut glasses = Glasses::new();
        busy(&mut glasses);
        choose(Some(&bytes)).unwrap();
        glasses.rest(100);
        let mut cmds = ShellCmdQueue::new();
        glasses.app.on_input(AppInput::CrownPress, &glasses.sys, &mut glasses.anim, &mut cmds);
        assert!(matches!(cmds.first(), Some(ShellCmd::OpenMenu)), "{name}");
        let all = hits(0, &glasses.sys, None);
        drop(glasses);
        for (at, hit) in all.iter().enumerate() {
            let mut glasses = Glasses::new();
            busy(&mut glasses);
            choose(Some(&bytes)).unwrap();
            glasses.rest(100);
            for _ in 0..=at {
                glasses.down();
            }
            let mut cmds = ShellCmdQueue::new();
            glasses.app.on_input(AppInput::CrownPress, &glasses.sys, &mut glasses.anim, &mut cmds);
            assert!(!cmds.iter().any(|cmd| matches!(cmd, ShellCmd::OpenMenu)), "{name} {at}");
            assert!(glasses.app.view() != View::Glance || glasses.app.struck().is_some() || !cmds.is_empty(), "{name} {at} {:?}", hit.2.act);
        }
    }
}

/// The crown passes over what leads to the Agents page; everything else is reached as before.
#[test]
fn without_agents_to_show_no_press_leads_to_their_page() {
    let mut left_out = 0;
    for (name, bytes) in golden() {
        let mut glasses = Glasses::new();
        busy(&mut glasses);
        choose(Some(&bytes)).unwrap();
        glasses.rest(100);
        let leads = |hit: &(u8, u8, Hit)| matches!(hit.2.act, Act::Agent(_) | Act::Agents);
        let all = hits(0, &glasses.sys, None);
        glasses.sys.agents = false;
        let some = hits(0, &glasses.sys, None);
        assert!(!some.iter().any(leads), "{name}");
        let kept: List<_> = all.iter().filter(|hit| !leads(hit)).map(|hit| (hit.0, hit.1)).collect();
        assert_eq!(some.iter().map(|hit| (hit.0, hit.1)).collect::<List<_>>(), kept, "{name}");
        left_out += all.len() - some.len();
        for at in 0..some.len() {
            glasses.app.on_enter(&glasses.sys);
            glasses.rest(100);
            for _ in 0..=at {
                glasses.down();
            }
            glasses.press();
            assert_ne!(glasses.app.view(), View::Agents, "{name} {at}");
        }
    }
    assert!(left_out > 0, "no layout here leads to the agents");
}

#[test]
fn a_full_page_gives_up_its_last_rows_and_widgets_and_never_overflows() {
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    choose(Some(&template("focus-list"))).unwrap();
    glasses.rest(100);
    let (whole, over) = frame(&mut glasses);
    assert!(!over && counts().1 == 0);
    glasses.sys.words_above = (GPU_CMD_WORDS - whole + 900) as u16;
    let (less, over) = frame(&mut glasses);
    assert!(!over && less < whole && counts().1 > 0, "{less} of {whole}");
    assert!(less + glasses.sys.words_above as usize <= GPU_CMD_WORDS);
    glasses.sys.words_above = 0;
}

#[test]
fn a_preview_takes_the_place_of_home_and_gives_it_back() {
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    glasses.rest(100);
    let own = hash(&glasses);
    let plain = format!("{:?}", glasses.app.compose(&glasses.sys, &|text| text.len() as f32 * 8.0).lines.iter().map(|line| line.text.clone()).collect::<List<_>>());
    preview(Some(&template("clock-only")), 0).unwrap();
    glasses.rest(20);
    assert!(glasses.app.on_made() && glasses.app.stays_awake());
    assert_ne!(hash(&glasses), own);
    let mut bad = template("clock-only");
    bad[5] ^= 0x55;
    assert!(preview(Some(&bad), 0).is_err());
    assert!(previewing(), "one that is refused changes nothing");
    preview(None, 0).unwrap();
    glasses.rest(20);
    assert_eq!((hash(&glasses), format!("{:?}", glasses.app.compose(&glasses.sys, &|text| text.len() as f32 * 8.0).lines.iter().map(|line| line.text.clone()).collect::<List<_>>())), (own, plain));
}

#[test]
fn whatever_passes_the_check_can_be_drawn() {
    let golden = golden();
    let mut seed = 0x2545_F491u32;
    let mut next = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below
    };
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    let mut drawn = 0;
    for round in 0..60_000 {
        let mut bytes = golden[next(golden.len())].1.clone();
        for _ in 0..1 + next(3) {
            let at = next(bytes.len());
            bytes[at] = if next(2) == 0 { next(256) as u8 } else { bytes[at].wrapping_add(1) };
        }
        if choose(Some(&bytes)).is_err() {
            continue;
        }
        glasses.sys.minute = (round % 60) as u8;
        glasses.app.tick(0.02, &glasses.sys, &mut glasses.anim, &mut ShellCmdQueue::new());
        if drawn < 400 {
            let (words, over) = frame(&mut glasses);
            assert!(!over, "{words} words");
        }
        for page in 0..3 {
            hits(page, &glasses.sys, Some("Book the van for Friday"));
        }
        drawn += 1;
    }
    std::eprintln!("{drawn} drawn");
    assert!(drawn > 1_000);
}

/// The words a page draws, laid out with letters eight wide.
fn shown(glasses: &Glasses) -> List<std::string::String> {
    let mut out = List::new();
    let facts = Facts::new(board(), &glasses.sys, None);
    let layout = layout().unwrap();
    each(&layout, 0, &facts, |_, widget, on| {
        if let Some(hot) = on.filter(|_| widget.kind != Kind::Clock) {
            lay(&layout, widget, &facts, hot, &|text, _| text.len() as f32 * 8.0, &mut |op| match op {
                Op::Text { words, .. } => out.push(words.into()),
                Op::Bar { h: 12, .. } => out.push("|".into()),
                Op::Line { .. } => out.push(">".into()),
                _ => {}
            }, &mut |_| {});
        }
    });
    out
}

fn song(title: &str, state: &str) -> io_local_bt::ams::NowPlaying {
    io_local_bt::ams::NowPlaying::from_reports(&[(0, 0, "Tunes"), (0, 1, state), (2, 0, "Juno Marsh"), (2, 1, "Harbour"), (2, 2, title)], &[2, 3], 0)
}

#[test]
fn music_is_shown_in_each_way_and_nothing_playing_is_said_quietly() {
    let mut glasses = Glasses::new();
    choose(Some(&template("music-parts"))).unwrap();
    glasses.sys.ble_connected = true;
    glasses.rest(100);
    assert_eq!(shown(&glasses), ["Nothing playing", "Quiet"]);
    let nothing = hash(&glasses);
    assert!(hits(0, &glasses.sys, None).is_empty(), "there is nothing to open");

    now_playing(&song("Slow Tide", "1,1.0,5"));
    glasses.rest(100);
    assert_ne!(hash(&glasses), nothing);
    assert_eq!(shown(&glasses), [">", ">", ">", "Tunes", "Slow Tide", "Juno Marsh", ">", ">", ">", "Slow Tide - Juno Marsh", "Playing: Slow Tide, Juno Marsh, Harbour, Tunes"]);
    let playing = hash(&glasses);
    // The place in the track is not on it: nothing is drawn as time goes by.
    now_playing(&song("Slow Tide", "1,1.0,55"));
    glasses.rest(5_000);
    assert_eq!(hash(&glasses), playing);
    assert!(!glasses.app.capabilities().continuous_render);

    now_playing(&song("Slow Tide", "0,0.0,55"));
    glasses.rest(100);
    assert_ne!(hash(&glasses), playing);
    assert_eq!(shown(&glasses), ["|", "|", "Tunes", "Slow Tide", "Juno Marsh", "|", "|", "Slow Tide - Juno Marsh"]);

    // A long title is cut inside the widget; one that plays without a title has its player's name.
    now_playing(&song(&"long title ".repeat(9), "1,1.0,5"));
    glasses.rest(100);
    assert!(shown(&glasses)[4].ends_with("...") && !frame(&mut glasses).1);
    now_playing(&song("", "1,1.0,5"));
    glasses.rest(100);
    assert_eq!(shown(&glasses)[4], "Tunes");

    // Without the phone there is nothing to say about it.
    now_playing(&io_local_bt::ams::NowPlaying::new());
    glasses.sys.ble_connected = false;
    glasses.rest(100);
    assert_eq!(shown(&glasses), ["Quiet"]);
}

#[test]
fn a_press_on_the_music_opens_its_page() {
    let mut glasses = Glasses::new();
    choose(Some(&template("music-parts"))).unwrap();
    glasses.sys.ble_connected = true;
    now_playing(&song("Slow Tide", "1,1.0,5"));
    glasses.rest(100);
    glasses.down();
    let mut cmds = ShellCmdQueue::new();
    glasses.app.on_input(AppInput::CrownPress, &glasses.sys, &mut glasses.anim, &mut cmds);
    assert!(matches!(cmds.first(), Some(ShellCmd::OpenApp { app: AppId::Music, .. })), "{cmds:?}");
}

#[test]
fn the_phone_is_asked_for_music_only_while_a_dashboard_shows_it_and_the_built_in_home_never_changes_with_it() {
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    glasses.rest(100);
    let home = hash(&glasses);
    now_playing(&song("Slow Tide", "1,1.0,5"));
    glasses.rest(100);
    assert_eq!((hash(&glasses), wants_music()), (home, (false, false)));
    choose(Some(&template("focus-list"))).unwrap();
    assert_eq!(wants_music(), (false, false));
    preview(Some(&template("music-parts")), 0).unwrap();
    assert_eq!(wants_music(), (true, false), "looked at only");
    preview(None, 0).unwrap();
    assert_eq!(wants_music(), (false, false));
    choose(Some(&template("music-parts"))).unwrap();
    assert_eq!(wants_music(), (true, true));
    // One that is refused changes nothing.
    assert!(choose(Some(&[0; 40])).is_err());
    assert_eq!(wants_music(), (true, true));
    choose(None).unwrap();
    assert_eq!(wants_music(), (false, false));
}

#[test]
fn a_made_dashboard_has_one_small_clock_when_something_it_shows_is_old() {
    let mut glasses = Glasses::new();
    busy(&mut glasses);
    choose(Some(&template("focus-list"))).unwrap();
    glasses.rest(100);
    let clock = |glasses: &Glasses| signs(&glasses.sys).contains(&(Glyph::Timer, tier::QUIET));
    let first = hash(&glasses);
    update_feed(FIELD_FRESH, b"1 1 1 1 1");
    glasses.rest(100);
    assert!(!clock(&glasses) && hash(&glasses) == first);
    update_feed(FIELD_FRESH, b"1 200 1 1 1");
    glasses.rest(100);
    assert!(clock(&glasses));
    assert_ne!(hash(&glasses), first);
    assert!(!frame(&mut glasses).1);

    // Music has no age: the phone takes it back itself. So has a dashboard with only that.
    choose(Some(&template("music-parts"))).unwrap();
    assert!(!clock(&glasses));
}

#[test]
fn a_data_card_says_its_value_when_it_is_old_and_when_it_is_not_set_up() {
    let mut glasses = Glasses::new();
    choose(Some(&template("data-parts"))).unwrap();
    glasses.rest(100);
    assert_eq!(shown(&glasses), ["Data card 1", "Waiting for Lens", "Data card 2", "Waiting for Lens"]);
    update_feed(FIELD_DATA_CARDS, "15\u{1f}B\u{fc}ro\u{1f}21.4 C\u{1f}15\u{1f}\u{1f}\u{1f}15\u{1f}Queue\u{1f}".as_bytes());
    glasses.rest(100);
    assert_eq!(shown(&glasses), ["Buro", "21.4 C", "Data card 2", "Set up in Lens"]);
    assert_eq!(board().data_card(2), Some(DataCard { label: "Queue", value: "", old: false }));
    assert_eq!(board().data_card(3), None);
    let good = hash(&glasses);
    // The phone falls silent: the value stays, with its mark, and the page is drawn again for it.
    uptime(14 * 60_000);
    glasses.rest(100);
    assert_eq!(hash(&glasses), good);
    uptime(15 * 60_000);
    glasses.rest(100);
    assert_ne!(hash(&glasses), good);
    assert!(shown(&glasses).len() > 4 && !frame(&mut glasses).1);
    // Old already when it came, and more than there is room for.
    let long = std::format!("0\u{1f}{}\u{1f}{}\u{1f}9999\u{1f}{}\u{1f}{}\u{1f}9999\u{1f}{}\u{1f}{}", "a".repeat(16), "1".repeat(20), "b".repeat(16), "2".repeat(20), "c".repeat(16), "3".repeat(20));
    assert_eq!(long.len(), DATA_BYTES - 3);
    update_feed(FIELD_DATA_CARDS, long.as_bytes());
    assert!(board().data_card(0).unwrap().old && board().data_card(2).unwrap().value.len() == 20);
    for bad in ["", "x", "1\u{1f}", "\u{1f}\u{1f}\u{1f}\u{1f}"] {
        update_feed(FIELD_DATA_CARDS, bad.as_bytes());
        glasses.rest(100);
        frame(&mut glasses);
    }
}
