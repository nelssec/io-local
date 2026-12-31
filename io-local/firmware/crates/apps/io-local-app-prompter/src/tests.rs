//! The scripts' desk against a store that is only a table, the setting in lines, and the page:
//! scrolling, by hand, speed, pauses, going back, the end, and what the phone may send.

use super::desk::{self, BEGIN, DELETE, PART, PLACES, Result as Said};
use super::*;
use io_local_layout::link::{Info, NotKept};
use std::collections::BTreeMap;
use std::format;
use std::string::{String as Text, ToString};
use std::vec::Vec;

/// Where the store puts what it is given; `steps` more puts and the power is gone.
#[derive(Default, Clone)]
struct Table {
    held: BTreeMap<u8, Vec<u8>>,
    puts: usize,
    left: Option<usize>,
    refuse: Option<NotKept>,
}

impl Keep for Table {
    fn info(&mut self, _slot: u8) -> Info {
        Info::EMPTY
    }

    fn read(&mut self, slot: u8, out: &mut [u8; PAGE]) -> Option<usize> {
        let bytes = self.held.get(&slot)?;
        out[..bytes.len()].copy_from_slice(bytes);
        Some(bytes.len())
    }

    fn put(&mut self, slot: u8, what: Option<(&str, &[u8])>) -> Result<bool, NotKept> {
        if let Some(why) = self.refuse {
            return Err(why);
        }
        if self.left == Some(0) {
            return Err(NotKept::Never);
        }
        self.left = self.left.map(|left| left - 1);
        self.puts += 1;
        assert!((8..=8 + PLACES as u8).contains(&slot), "a dashboard's place: {slot}");
        self.held.insert(slot, what.unwrap().1.to_vec());
        Ok(true)
    }
}

fn begin(id: u8, slot: u8, name: &str, text: &[u8]) -> Vec<u8> {
    let mut message = std::vec![1, 7, BEGIN, id, slot];
    message.extend((text.len() as u16).to_le_bytes());
    message.extend(desk::crc(0, text).to_le_bytes());
    message.extend(name.as_bytes());
    message
}

fn part(id: u8, at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut message = std::vec![1, 7, PART, id];
    message.extend((at as u16).to_le_bytes());
    message.extend(bytes);
    message
}

fn settle(desk: &mut Desk, table: &mut Table) -> Option<Answer> {
    let mut said = None;
    while desk.waits() {
        said = desk.work(table).expect("the table is always ready").or(said);
    }
    said
}
use super::desk::Answer;

/// As Lens sends a script.
fn send(desk: &mut Desk, table: &mut Table, slot: u8, name: &str, text: &str) -> Answer {
    let text = text.as_bytes();
    let mut answer = desk.take(&begin(9, slot, name, text)).unwrap().unwrap();
    while answer.result == Said::Done && (answer.next as usize) < text.len() {
        let from = answer.next as usize;
        let to = (from / PAGE * PAGE + PAGE).min(text.len());
        for at in (from..to).step_by(440) {
            assert_eq!(desk.take(&part(9, at, &text[at..to.min(at + 440)])), Ok(None));
        }
        answer = settle(desk, table).expect("an answer");
    }
    answer
}

const SPEECH: &str = "Good evening, and thank you all for coming out on a night like this one.\n\nWhen we started, there were four of us in a room with one window. We had a kettle, a borrowed table and no idea what we were doing.\n\nTonight there are three hundred of you. So first, a few words of thanks.\nTo my wife, who heard every version of this.\n\nAnd to everyone who asked the same question twice, because the second time we listened.";

struct Rig {
    app: PrompterApp,
    desk: Desk,
    table: Table,
    sys: SystemSnapshot,
    anim: DefaultAnimBank,
    cmds: ShellCmdQueue,
    told: Vec<PrompterWhere>,
    opened: usize,
}

impl Rig {
    fn new(scripts: &[(&str, &str)]) -> Self {
        let mut rig = Self { app: PrompterApp::new(), desk: Desk::new(), table: Table::default(), sys: SystemSnapshot { now_ms: 5_000, ..SystemSnapshot::default() }, anim: DefaultAnimBank::new(), cmds: ShellCmdQueue::new(), told: Vec::new(), opened: 0 };
        rig.desk.start(&mut rig.table);
        for (name, text) in scripts {
            assert_eq!(send(&mut rig.desk, &mut rig.table, 0, name, text).result, Said::Done);
        }
        rig.round();
        rig
    }

    /// With this script open.
    fn reading(text: &str) -> Self {
        let mut rig = Self::new(&[("Talk", text)]);
        rig.app.on_enter(&rig.sys);
        rig.press();
        rig.go(100);
        assert_eq!(rig.app.open_slot(), Some(1));
        rig
    }

    fn round(&mut self) {
        self.app.look(&mut self.desk);
        settle(&mut self.desk, &mut self.table);
        self.app.look(&mut self.desk);
        self.app.load(&self.desk, &mut self.table);
        for cmd in std::mem::take(&mut self.cmds) {
            match cmd {
                ShellCmd::SendPrompter(place) => self.told.push(place),
                ShellCmd::OpenApp { app: AppId::Prompter, .. } => self.opened += 1,
                other => panic!("{other:?}"),
            }
        }
    }

    fn tick(&mut self, ms: u32) {
        self.sys.now_ms += ms;
        self.app.tick(ms as f32 / 1_000.0, &self.sys, &mut self.anim, &mut self.cmds);
        self.round();
    }

    fn go(&mut self, ms: u32) {
        for _ in 0..ms / 10 {
            self.tick(10);
        }
    }

    fn input(&mut self, input: AppInput) {
        self.app.on_input(input, &self.sys, &mut self.anim, &mut self.cmds);
        self.round();
    }

    fn press(&mut self) {
        self.input(AppInput::CrownPress);
    }

    fn turn(&mut self, steps: i16) {
        self.input(AppInput::CrownRotate(steps));
    }

    fn say(&mut self, message: PrompterMessage) {
        self.app.on_protocol(&AppPayload::Prompter(message), &self.sys, &mut self.cmds);
        self.round();
    }

    fn line(&self) -> usize {
        self.app.line().0
    }

    fn hash(&self) -> u64 {
        let mut hasher = StateHasher::new();
        self.app.state_hash(&mut hasher);
        hasher.finish()
    }

    /// Runs `ms`, and gives the furthest the text moved in ten milliseconds, in pixels.
    fn fastest(&mut self, ms: u32) -> f32 {
        let mut most = 0.0f32;
        for _ in 0..ms / 10 {
            let was = self.app.position();
            self.tick(10);
            most = most.max((self.app.position() - was).abs() * PITCH);
        }
        most
    }
}

// --- The desk -----------------------------------------------------------------------------------

fn long(bytes: usize, seed: usize) -> Text {
    (0..).flat_map(|n| format!("word{} ", n * 7 + seed).into_bytes()).take(bytes).map(char::from).collect()
}

#[test]
fn scripts_come_a_page_at_a_time_and_are_there_after_a_restart() {
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let texts = [long(1, 0), long(PAGE, 1), long(PAGE + 1, 2), long(MAX_TEXT, 3)];
    for (at, text) in texts.iter().enumerate() {
        let answer = send(&mut desk, &mut table, 0, &format!("Script {at}"), text);
        assert_eq!((answer.result, answer.next as usize, answer.slot as usize), (Said::Done, text.len(), at + 1));
    }
    assert_eq!(table.puts, (1 + 1 + 2 + 8) + 4, "one page for each page, and the list once a script");
    let mut again = Desk::new();
    again.start(&mut table);
    assert_eq!(again.list(), desk.list());
    let mut out = [0; PAGE];
    for (slot, text) in texts.iter().enumerate() {
        let mut got: Vec<u8> = Vec::new();
        for page in 0..text.len().div_ceil(PAGE) {
            let len = again.read(&mut table, slot as u8, page, &mut out).unwrap();
            got.extend(&out[..len]);
        }
        assert_eq!(got, text.as_bytes());
    }
    // The list as the phone gets it.
    let state = again.state(1);
    assert_eq!(state[..9], [1, 7, 0x81, 1, 1, 32 - 12, 1, 130, 0]);
    assert_eq!(state[9..11], ((PAGE + 1) as u16).to_le_bytes());
    assert_eq!((state[15], &state[16..24]), (8, &b"Script 2"[..]));
    assert_eq!(state.len(), 103);
}

#[test]
fn a_script_cut_short_was_never_there_and_the_one_it_replaces_stays_whole() {
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let (old, new) = (long(5_000, 1), long(6_000, 2));
    send(&mut desk, &mut table, 0, "Talk", &old);
    for steps in 0..=5 {
        let mut table = Table { left: Some(steps), ..table.clone() };
        let mut desk = Desk::new();
        desk.start(&mut table);
        let answer = send(&mut desk, &mut table, 1, "Talk", &new);
        assert_eq!(answer.result == Said::Done, steps >= 5, "after {steps}: {answer:?}");
        let mut desk = Desk::new();
        desk.start(&mut table);
        let want = if steps >= 5 { &new } else { &old };
        let mut app = PrompterApp::new();
        app.look(&mut desk);
        app.open(0);
        while app.loads() {
            app.load(&desk, &mut table);
        }
        assert_eq!(app.text(), want, "after {steps}");
    }
    // The link goes away in the middle, and it is sent again from the start.
    let answer = desk.take(&begin(1, 1, "Talk", new.as_bytes())).unwrap().unwrap();
    assert_eq!((answer.result, answer.next), (Said::Done, 0));
    let _ = desk.take(&part(1, 0, &new.as_bytes()[..440]));
    assert_eq!(send(&mut desk, &mut table, 1, "Talk", &new).result, Said::Done);
    // And once more: it is there already, so nothing is written.
    let puts = table.puts;
    assert_eq!(send(&mut desk, &mut table, 1, "Talk", &new).next, 6_000);
    assert_eq!(table.puts, puts);
}

#[test]
fn pieces_lost_doubled_or_damaged_are_asked_for_again() {
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let text = long(3_000, 1);
    let bytes = text.as_bytes();
    assert_eq!(desk.take(&part(4, 0, &bytes[..440])).unwrap().unwrap().result, Said::Again, "of nothing that was begun");
    desk.take(&begin(4, 0, "A", bytes)).unwrap();
    assert_eq!(desk.take(&part(4, 0, &bytes[..440])), Ok(None));
    // One lost: from the start of the page. A doubled one is taken again.
    let answer = desk.take(&part(4, 880, &bytes[880..1320])).unwrap().unwrap();
    assert_eq!((answer.result, answer.next), (Said::Again, 0));
    for at in [0, 0, 440, 880, 1320, 1760] {
        assert_eq!(desk.take(&part(4, at, &bytes[at..(at + 440).min(PAGE)])), Ok(None));
    }
    // While the page is being stored another copy says nothing, and another script waits.
    assert_eq!(desk.take(&part(4, 1760, &bytes[1760..PAGE])), Ok(None));
    assert_eq!(desk.take(&begin(5, 0, "B", b"x")).unwrap().unwrap().result, Said::Busy);
    assert_eq!(settle(&mut desk, &mut table).unwrap().next as usize, PAGE);
    // The answer was lost, and the page comes again: the next one is asked for.
    let answer = desk.take(&part(4, 0, &bytes[..440])).unwrap().unwrap();
    assert_eq!((answer.result, answer.next as usize), (Said::Again, PAGE));
    // Damaged on the way: the checksum at the end says so, and nothing is in the list.
    let mut bad = bytes[PAGE..PAGE + 440].to_vec();
    bad[7] ^= 1;
    desk.take(&part(4, PAGE, &bad)).unwrap();
    for at in [PAGE + 440, PAGE + 880] {
        desk.take(&part(4, at, &bytes[at..(at + 440).min(3_000)])).unwrap();
    }
    let answer = settle(&mut desk, &mut table).unwrap();
    assert_eq!((answer.result, answer.next), (Said::Again, 0));
    assert!(desk.list().get(0).is_none());
    // Past the end of a page, or of the script.
    desk.take(&begin(6, 0, "A", b"abc")).unwrap();
    assert_eq!(desk.take(&part(6, 0, b"abcd")).unwrap().unwrap().result, Said::Again);
}

#[test]
fn what_cannot_be_kept_is_refused_with_the_reason() {
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    let refused = |desk: &mut Desk, message: &[u8]| desk.take(message).unwrap().unwrap().result;
    assert_eq!(refused(&mut desk, &begin(1, 0, "", b"abc")), Said::Refused);
    assert_eq!(refused(&mut desk, &begin(1, 0, &"n".repeat(41), b"abc")), Said::Refused);
    assert_eq!(refused(&mut desk, &begin(1, 0, "a\nb", b"abc")), Said::Refused);
    assert_eq!(refused(&mut desk, &begin(1, 9, "a", b"abc")), Said::Refused);
    assert_eq!(refused(&mut desk, &begin(1, 0, "a", b"")), Said::Refused);
    assert_eq!(refused(&mut desk, &begin(1, 0, "a", long(MAX_TEXT + 1, 0).as_bytes())), Said::Refused);
    assert_eq!(refused(&mut desk, &[1, 7, DELETE, 1, 3]), Said::NoSuch);
    assert_eq!(refused(&mut desk, &[1, 7, DELETE, 1, 0]), Said::NoSuch);
    assert_eq!(refused(&mut desk, &[1, 7, DELETE, 1]), Said::Refused);
    for other in [&[1u8, 7][..], &[1, 7, 1], &[1, 7, 5, 1, 1], &[1, 5, 2, 1, 1], &[]] {
        assert_eq!(desk.take(other), Err(()), "not the desk's");
    }
    // Four of the longest fill the pages; a fifth, of any length, has none.
    for at in 0..4 {
        assert_eq!(send(&mut desk, &mut table, 0, "Long", &long(MAX_TEXT, at)).result, Said::Done);
    }
    assert_eq!(refused(&mut desk, &begin(1, 0, "a", b"abc")), Said::Full);
    desk.take(&[1, 7, DELETE, 3, 2]).unwrap();
    assert_eq!(settle(&mut desk, &mut table).unwrap(), Answer { op: DELETE, id: 3, result: Said::Done, next: 0, slot: 2 });
    for at in 0..5 {
        assert_eq!(send(&mut desk, &mut table, 0, "Short", &long(10 + at, at)).result, Said::Done);
    }
    assert_eq!(refused(&mut desk, &begin(1, 0, "a", b"abc")), Said::Full, "eight scripts");
    // The chip does not take it.
    for (why, said) in [(NotKept::Never, Said::NotKept), (NotKept::OldSound, Said::OldSound)] {
        table.refuse = Some(why);
        desk.take(&[1, 7, DELETE, 3, 1]).unwrap();
        assert_eq!(settle(&mut desk, &mut table).unwrap().result, said);
        assert!(desk.list().get(0).is_some());
    }
    table.refuse = Some(NotKept::Later);
    desk.take(&[1, 7, DELETE, 3, 1]).unwrap();
    assert_eq!(desk.work(&mut table), Err(()));
    assert!(desk.waits());
    assert_eq!(desk.cannot().unwrap().result, Said::NotKept);
    assert!(!desk.waits());
}

#[test]
fn a_list_that_is_damaged_or_of_another_version_is_no_scripts_and_never_a_panic() {
    let (mut desk, mut table) = (Desk::new(), Table::default());
    desk.start(&mut table);
    send(&mut desk, &mut table, 0, "Talk", SPEECH);
    let good = table.held[&8].clone();
    for at in 0..good.len() {
        for value in [0, 1, 33, 0xFF] {
            let mut bytes = good.clone();
            bytes[at] = value;
            table.held.insert(8, bytes);
            let mut desk = Desk::new();
            desk.start(&mut table);
            let mut app = PrompterApp::new();
            app.look(&mut desk);
            for slot in 0..8 {
                app.open(slot);
                while app.loads() {
                    app.load(&desk, &mut table);
                }
            }
        }
    }
    table.held.insert(8, std::vec![1; 30]);
    let mut desk = Desk::new();
    desk.start(&mut table);
    assert!(desk.list().scripts.iter().all(|script| script.len == 0));
}

// --- Lines --------------------------------------------------------------------------------------

fn set(text: &str) -> Vec<Text> {
    let mut lines = Lines::new();
    lines.set(text);
    (0..lines.len()).map(|at| lines.line(text, at).to_string()).collect()
}

#[test]
fn words_are_set_in_lines_that_fit_and_none_is_lost() {
    let lines = set(SPEECH);
    assert_eq!(lines[..4], ["Good evening, and thank you all", "for coming out on a night like", "this one.", ""]);
    let words = |text: &str| text.split_whitespace().map(Text::from).collect::<Vec<_>>();
    assert_eq!(words(&lines.join(" ")), words(SPEECH));
    let accents = "Zoë café naïve ".repeat(40);
    assert_eq!(words(&set(&accents).join(" ")), words(&accents));
    // A word longer than a line is broken, and what follows it goes on.
    let lines = set(&format!("{} end", "W".repeat(40)));
    assert!(lines.len() == 3 && lines[0].len() == 17 && lines[2].ends_with(" end"), "{lines:?}");
    assert_eq!(set("你好世界你好世界你好世界你好世界你好世界"), ["你好世界你好世界你好世界你好世", "界你好世界"]);
}

#[test]
fn breaks_begin_paragraphs_and_several_leave_one_blank_line() {
    assert_eq!(set("\n\n  One\n\n\n\nTwo\nThree\n\n\n"), ["One", "", "Two", "Three"]);
    assert_eq!(set(""), Vec::<Text>::new());
    assert_eq!(set(" \n \n"), Vec::<Text>::new());
    let mut lines = Lines::new();
    lines.set(&"a\n".repeat(3_000));
    assert!(lines.cut && lines.len() == wrap::MAX_LINES);
    lines.set("a");
    assert!(!lines.cut && lines.len() == 1);
    // A full script of ordinary writing has room to spare.
    lines.set(&SPEECH.repeat(45)[..MAX_TEXT]);
    assert!(!lines.cut && (500..900).contains(&lines.len()), "{}", lines.len());
}

// --- The page -----------------------------------------------------------------------------------

#[test]
fn a_script_is_picked_from_the_list_with_the_crown_and_opens_by_hand() {
    let mut rig = Rig::new(&[("One", "First words"), ("Two", SPEECH), ("Three", "Third")]);
    rig.app.on_enter(&rig.sys);
    let listed = |rig: &Rig| rig.app.listed().map(|(name, on)| format!("{name}{}", if on { "*" } else { "" })).collect::<Vec<_>>();
    assert_eq!(listed(&rig), ["One*", "Two", "Three"]);
    rig.turn(5);
    assert_eq!(listed(&rig), ["One", "Two", "Three*"]);
    rig.turn(-1);
    rig.press();
    rig.go(100);
    assert_eq!((rig.app.open_slot(), rig.app.running(), rig.line()), (Some(2), false, 0));
    // The first of two presses opened it: it is taken back.
    rig.app.undo_press();
    assert_eq!(rig.app.open_slot(), None);
    // One is deleted on the phone: the list closes up.
    rig.desk.take(&[1, 7, DELETE, 1, 2]).unwrap();
    rig.round();
    assert_eq!(listed(&rig), ["One", "Three*"]);
    let mut empty = Rig::new(&[]);
    empty.app.on_enter(&empty.sys);
    empty.press();
    empty.turn(3);
    empty.go(100);
    assert_eq!((empty.app.open_slot(), empty.app.stays_awake()), (None, false));
}

#[test]
fn scrolling_takes_the_time_the_speed_says() {
    let text = "The quick brown fox jumps over the lazy dog again. ".repeat(60);
    for (wpm, turns) in [(130, 0), (60, -9), (300, 40)] {
        let mut rig = Rig::reading(&text);
        rig.press();
        rig.turn(turns);
        assert_eq!(rig.app.wpm(), wpm);
        let seconds = text.len() as f32 / (wpm as f32 * 0.1);
        rig.go((seconds * 500.0) as u32);
        assert!(rig.app.running());
        let half = rig.app.position() / rig.app.lines.len() as f32;
        assert!((half - 0.5).abs() < 0.03, "{wpm}: {half}");
        rig.go((seconds * 520.0) as u32);
        assert!(rig.app.ended() && !rig.app.running(), "{wpm}");
        assert_eq!(rig.told.last().map(|told| (told.ended, told.running, told.wpm)), Some((true, false, wpm)));
    }
}

/// What owners of other glasses complain about first.
#[test]
fn nothing_ever_jumps() {
    let mut rig = Rig::reading(&SPEECH.repeat(4));
    // Steady: at 130 words a minute a pixel takes about 50 ms.
    rig.press();
    assert!(rig.fastest(100) < 0.3, "it starts gently");
    assert!(rig.fastest(5_000) < 0.45);
    // A pause, and going on, and the speed at once from 130 to 300.
    rig.press();
    assert!(rig.fastest(1_000) < 0.45);
    let rests = rig.app.position();
    rig.go(500);
    assert_eq!(rig.app.position(), rests);
    rig.press();
    rig.turn(17);
    assert!(rig.fastest(3_000) < 1.0);
    rig.press();
    rig.go(1_000);
    // By hand, back a paragraph, and a word from the phone: however far, each is on its way for
    // a good third of a second, and gets there without going past.
    for step in 0..4 {
        let from = rig.app.position();
        match step {
            0 => rig.turn(1),
            1 => rig.input(AppInput::TempleTap),
            2 => rig.say(PrompterMessage::Place { slot: 1, word: 150 }),
            _ => rig.turn(-3),
        }
        let to = rig.app.to;
        let whole = to - from;
        let mut last = from;
        for ms in (10..=1_500).step_by(10) {
            rig.tick(10);
            let now = rig.app.position();
            assert!((now - last) * whole >= 0.0 && (to - now) * whole >= -1e-3, "step {step} at {ms}");
            assert!((now - last).abs() <= whole.abs() * 0.04 + 1e-3, "step {step} at {ms}: {}", now - last);
            last = now;
        }
        assert_eq!(rig.app.position(), to);
    }
}

#[test]
fn by_hand_a_click_of_the_crown_is_one_line() {
    let mut rig = Rig::reading(SPEECH);
    let last = rig.app.lines.len() - 1;
    // The gaps between paragraphs are passed over.
    let spoken: Vec<usize> = (1..=last).filter(|line| !rig.app.lines.is_blank(*line)).collect();
    assert_eq!(last - spoken.len(), 3);
    for line in spoken {
        rig.turn(1);
        rig.go(900);
        assert_eq!((rig.line(), rig.app.running()), (line, false));
    }
    assert!(rig.app.ended());
    rig.turn(1);
    rig.go(900);
    assert_eq!(rig.line(), last);
    rig.turn(-1);
    rig.go(900);
    assert_eq!((rig.line(), rig.app.ended()), (last - 1, false));
    // From where a pause left it, part of the way through a line, too.
    let mut rig = Rig::reading(&SPEECH.repeat(3));
    rig.press();
    rig.go(6_700);
    rig.press();
    rig.go(1_000);
    let line = rig.line();
    let next = if rig.app.lines.is_blank(line + 1) { line + 2 } else { line + 1 };
    let back = if rig.app.lines.is_blank(line - 1) { line - 2 } else { line - 1 };
    for (steps, want) in [(1, next), (-1, line), (-1, back)] {
        rig.turn(steps);
        rig.go(900);
        assert_eq!(rig.line(), want);
    }
    assert_eq!(rig.app.wpm(), 130, "the speed is left alone");
}

#[test]
fn the_crown_changes_the_speed_while_it_scrolls_and_shows_it_for_a_moment() {
    let mut rig = Rig::reading(&SPEECH.repeat(4));
    rig.press();
    rig.go(300);
    let was = rig.hash();
    rig.turn(2);
    assert_ne!(rig.hash(), was);
    assert_eq!((rig.app.wpm(), rig.app.speed_until.is_some()), (150, true));
    rig.go(2_100);
    assert!(rig.app.speed_until.is_none());
    rig.turn(-100);
    assert_eq!(rig.app.wpm(), SLOWEST);
    rig.turn(100);
    assert_eq!(rig.app.wpm(), FASTEST);
    assert_eq!(rig.desk.list().speed(), 130, "not written while it scrolls");
    rig.press();
    rig.go(100);
    assert_eq!(rig.desk.list().speed(), 300);
    let mut desk = Desk::new();
    desk.start(&mut rig.table);
    let mut app = PrompterApp::new();
    app.look(&mut desk);
    assert_eq!(app.wpm(), 300, "after a restart");
}

#[test]
fn a_tap_goes_back_a_paragraph_and_scrolling_goes_on() {
    let mut rig = Rig::reading(SPEECH);
    let first = |rig: &Rig, words: &str| (0..rig.app.lines.len()).find(|at| rig.app.lines.line(rig.app.text(), *at).starts_with(words)).unwrap();
    let (second, third) = (first(&rig, "When we"), first(&rig, "Tonight"));
    // Two gaps on the way.
    rig.turn(third as i16 - 2 + 2);
    rig.press();
    rig.go(300);
    // Well into it: its own start. Just begun: the one before.
    rig.input(AppInput::TempleTap);
    rig.go(500);
    assert_eq!((rig.line(), rig.app.running()), (third, true));
    rig.input(AppInput::TempleTap);
    rig.go(500);
    assert_eq!(rig.line(), second);
    for _ in 0..4 {
        rig.input(AppInput::TempleTap);
    }
    rig.go(500);
    assert_eq!((rig.line(), rig.app.running()), (0, true));
}

#[test]
fn a_press_pauses_goes_on_and_at_the_end_goes_to_the_start_and_a_second_press_takes_it_back() {
    let mut rig = Rig::reading(SPEECH);
    rig.press();
    assert!(rig.app.running());
    rig.press();
    assert!(!rig.app.running());
    rig.app.undo_press();
    assert!(rig.app.running());
    rig.app.undo_press();
    assert!(rig.app.running(), "once only");
    rig.press();
    rig.turn(100);
    rig.go(900);
    assert!(rig.app.ended());
    rig.press();
    rig.app.undo_press();
    assert!(rig.app.ended());
    rig.press();
    rig.go(900);
    assert_eq!((rig.line(), rig.app.running()), (0, false));
}

#[test]
fn a_script_opens_where_it_was_left_until_it_is_another() {
    let mut rig = Rig::reading(SPEECH);
    rig.turn(5);
    rig.app.on_exit();
    rig.app.on_enter(&rig.sys);
    rig.press();
    rig.go(100);
    assert_eq!((rig.line(), rig.app.resumed), (6, true));
    // There a tap is the way to the start.
    rig.input(AppInput::TempleTap);
    rig.go(900);
    assert_eq!((rig.line(), rig.app.resumed), (0, false));
    rig.turn(100);
    rig.app.on_exit();
    rig.app.on_enter(&rig.sys);
    rig.press();
    rig.go(100);
    assert_eq!(rig.line(), 0, "read to its end");
    // Changed on the phone while it is open.
    rig.turn(4);
    let changed = format!("Another start. {SPEECH}");
    send(&mut rig.desk, &mut rig.table, 1, "Talk", &changed);
    rig.go(100);
    assert_eq!((rig.app.open_slot(), rig.app.line()), (Some(1), (0, "Another start. Good evening,")));
}

#[test]
fn the_display_stays_on_while_it_scrolls_and_some_minutes_by_hand() {
    let mut rig = Rig::reading(&SPEECH.repeat(30));
    rig.press();
    rig.go(HAND_AWAKE_MS + 60_000);
    assert!(rig.app.running() && rig.app.stays_awake());
    rig.press();
    rig.go(HAND_AWAKE_MS - 1_000);
    assert!(rig.app.stays_awake());
    rig.turn(1);
    rig.go(HAND_AWAKE_MS - 1_000);
    assert!(rig.app.stays_awake());
    rig.go(2_000);
    assert!(!rig.app.stays_awake());
    // The display was off for a while: it does not run on by itself.
    rig.press();
    rig.go(1_000);
    let line = rig.line();
    rig.tick(60_000);
    rig.go(1_000);
    assert_eq!((rig.app.running(), rig.line()), (false, line));
}

#[test]
fn a_frame_is_asked_for_only_when_the_text_has_moved() {
    for (wpm, least, most) in [(130, 15, 23), (300, 18, 27), (60, 6, 12)] {
        let mut rig = Rig::reading(&"The quick brown fox jumps over the lazy dog again. ".repeat(60));
        rig.press();
        rig.turn((wpm - 130) / 10);
        rig.go(4_000);
        let (mut frames, mut looks, mut ms) = (0, 0, 0);
        while ms < 10_000 {
            let was = rig.hash();
            let wait = rig.app.look_in_ms().unwrap();
            rig.tick(wait);
            (ms, looks) = (ms + wait, looks + 1);
            frames += (rig.hash() != was) as u32;
        }
        println!("{wpm} words a minute: {} frames and {} looks a second", frames as f32 / 10.0, looks as f32 / 10.0);
        assert!((least * 10..=most * 10).contains(&frames), "{wpm}: {frames} in ten seconds");
    }
    let mut rig = Rig::reading(SPEECH);
    rig.go(2_000);
    let was = rig.hash();
    rig.go(5_000);
    assert_eq!((rig.hash(), rig.app.look_in_ms()), (was, None), "by hand nothing is drawn");
}

// --- The phone ----------------------------------------------------------------------------------

#[test]
fn the_phone_opens_a_script_and_it_begins_after_three_seconds() {
    let mut rig = Rig::new(&[("One", "First words"), ("Two", SPEECH)]);
    rig.say(PrompterMessage::Show { slot: 5, run: true });
    assert_eq!(rig.opened, 0, "there is none");
    rig.say(PrompterMessage::Show { slot: 2, run: true });
    assert_eq!(rig.opened, 1);
    rig.app.on_enter(&rig.sys);
    rig.go(1_000);
    assert_eq!((rig.app.open_slot(), rig.app.running(), rig.app.stays_awake()), (Some(2), false, true));
    rig.go(2_500);
    assert!(rig.app.running());
    rig.say(PrompterMessage::Run(false));
    assert!(!rig.app.running());
    rig.go(50);
    assert_eq!(rig.told.last(), Some(&PrompterWhere { slot: 2, running: false, ended: false, following: false, wpm: 130, word: 0 }));
    // Another while this one is open, and not to run.
    rig.say(PrompterMessage::Show { slot: 1, run: false });
    rig.go(4_000);
    assert_eq!((rig.app.open_slot(), rig.app.running()), (Some(1), false));
    // With the page left, what the phone says moves nothing.
    rig.app.on_exit();
    rig.say(PrompterMessage::Run(true));
    assert!(!rig.app.running());
}

/// The seam for following the wearer's voice.
#[test]
fn a_word_from_the_phone_moves_the_page_to_its_line() {
    let mut rig = Rig::reading(SPEECH);
    let words: Vec<&str> = SPEECH.split_whitespace().collect();
    for word in [0, 5, 20, 21, 40, 60, 3, words.len() - 1] {
        rig.say(PrompterMessage::Place { slot: 1, word: word as u16 });
        rig.go(1_500);
        let (_, line) = rig.app.line();
        assert!(line.split_whitespace().any(|one| one == words[word]), "word {word} {:?} in {line:?}", words[word]);
        assert!(!rig.app.running());
    }
    // One that is not there, or of another script, changes nothing.
    let at = rig.app.position();
    rig.say(PrompterMessage::Place { slot: 1, word: 9_999 });
    rig.say(PrompterMessage::Place { slot: 2, word: 0 });
    rig.go(1_000);
    assert_eq!(rig.app.position(), at);
    // It works while the page scrolls by itself, which goes on from there.
    rig.say(PrompterMessage::Place { slot: 1, word: 0 });
    rig.press();
    rig.say(PrompterMessage::Place { slot: 1, word: 40 });
    rig.go(1_000);
    assert!(rig.app.running() && rig.line() >= 6);
    // And what the glasses say of the line counts the same words.
    rig.press();
    rig.go(100);
    let told = rig.told.last().unwrap().word as usize;
    assert!(rig.app.lines.line(rig.app.text(), rig.app.goal()).starts_with(words[told]));
}

#[test]
fn the_time_left_is_in_steps_that_do_not_draw_the_eye() {
    for (seconds, words) in [(0, "10 s"), (9, "10 s"), (10, "20 s"), (59, "60 s"), (60, "1 min"), (89, "1 min"), (90, "2 min"), (600, "10 min")] {
        assert_eq!(left_words(seconds).as_str(), words);
    }
}

/// Between two paragraphs the next line is already the one to read, and no line's brightness jumps
/// as the gap goes by.
#[test]
fn a_gap_is_never_the_line_to_read() {
    let mut rig = Rig::reading(SPEECH);
    rig.press();
    for _ in 0..3_000 {
        rig.tick(10);
        assert!(!rig.app.line().1.is_empty());
    }
    let mut lines = Lines::new();
    lines.set("I\n\nA");
    assert_eq!((lines.is_blank(0), lines.is_blank(1), lines.is_blank(2)), (false, true, false));
}

// --- Following the voice --------------------------------------------------------------------------

fn follow(how: Follow, word: usize) -> PrompterMessage {
    PrompterMessage::Follow { slot: 1, how, lines: false, word: word as u16, pace: if how == Follow::Hears { 130 } else { 0 } }
}

/// A rig with the phone in reach, that can follow.
fn offered(text: &str) -> Rig {
    let mut rig = Rig::reading(text);
    rig.sys.ble_connected = true;
    rig.go(50);
    rig.say(follow(Follow::Waits, 0));
    rig
}

fn state(rig: &Rig) -> (Option<bool>, bool, Option<&'static str>) {
    (rig.app.following(), rig.app.running(), rig.app.sign())
}

#[test]
fn a_press_follows_while_the_phone_offers_it_and_the_crown_takes_over_until_the_next() {
    let text = SPEECH.repeat(3);
    let mut rig = offered(&text);
    assert_eq!(state(&rig), (None, false, Some("By hand  \u{b7}  press: follow my voice")), "an offer moves nothing");
    rig.press();
    rig.go(50);
    assert_eq!(state(&rig), (Some(false), false, Some("Waiting for your voice")));
    assert!(rig.told.last().unwrap().following);
    let words: Vec<&str> = text.split_whitespace().collect();
    for word in 0..40 {
        rig.say(follow(Follow::Hears, word));
        rig.go(450);
        let (_, line) = rig.app.line();
        assert!(word < 4 || words[word.saturating_sub(2)..word + 4].iter().any(|one| line.contains(one)), "word {word}: {line:?}");
    }
    assert_eq!(state(&rig), (Some(true), false, Some("Following your voice")));
    // A turn is one line, by hand, and the voice moves nothing any more.
    for take_over in [AppInput::CrownRotate(-1), AppInput::CrownPress] {
        rig.input(take_over);
        rig.go(1_500);
        let at = rig.app.position();
        assert!(!rig.told.last().unwrap().following);
        rig.say(follow(Follow::Hears, 80));
        rig.go(1_500);
        assert_eq!((rig.app.position(), state(&rig)), (at, (None, false, Some("By hand  \u{b7}  press: follow my voice"))));
        rig.press();
        rig.go(50);
        assert_eq!(rig.app.following(), Some(false));
    }
    // The first of two presses is taken back.
    rig.press();
    rig.app.undo_press();
    assert_eq!(rig.app.following(), Some(false));
}

#[test]
fn between_words_it_goes_on_at_the_wearers_pace_and_stands_still_when_none_come() {
    let text = SPEECH.repeat(3);
    let mut rig = offered(&text);
    rig.press();
    // A word every 0.46 s is 130 a minute; the phone tells of them three at a time.
    let mut last = 0.0;
    for word in (3..60).step_by(3) {
        rig.say(follow(Follow::Hears, word));
        let most = rig.fastest(1_380);
        assert!(most < 1.2, "word {word}: {most} px in 10 ms");
        assert!(rig.app.position() > last, "word {word}: it goes on");
        last = rig.app.position();
    }
    // The next word is a little behind where the page already is: it waits there.
    let to = rig.app.to;
    rig.say(follow(Follow::Hears, 57));
    assert!(rig.app.place(57).unwrap() < to);
    let was = rig.app.position();
    rig.go(300);
    assert!(rig.app.to >= to && rig.app.position() >= was);
    // Told of the same word again and again, it does not creep on.
    for _ in 0..20 {
        rig.say(follow(Follow::Hears, 57));
        rig.go(450);
    }
    assert!(rig.app.to < rig.app.place(61).unwrap());
    // Nothing more: still within two seconds, no more than three words on, and nothing is drawn.
    rig.go(2_500);
    let rests = rig.app.position();
    assert!(rests - was < 1.0, "{was} to {rests}");
    rig.go(5_000);
    assert_eq!((rig.app.position(), rig.app.look_in_ms()), (rests, None));
    // The link goes: the same, and the crown works.
    rig.sys.ble_connected = false;
    rig.tick(10);
    assert_eq!(rig.app.sign(), Some("Phone away  \u{b7}  turn: by hand"));
    rig.turn(1);
    rig.go(1_000);
    assert_eq!((rig.app.following(), rig.app.sign()), (None, None));
    rig.press();
    assert!(rig.app.running(), "without the phone a press scrolls");
}

#[test]
fn a_skipped_paragraph_and_a_line_said_again_are_clear_calm_moves() {
    let text = SPEECH.repeat(3);
    let mut rig = offered(&text);
    rig.press();
    rig.say(follow(Follow::Hears, 10));
    rig.go(2_000);
    for word in [60, 45] {
        let from = rig.app.position();
        rig.say(follow(Follow::Hears, word));
        let to = rig.app.place(word as u16).unwrap();
        let (whole, mut last) = (to - from, from);
        for ms in (10..=2_500).step_by(10) {
            rig.tick(10);
            let now = rig.app.position();
            assert!((now - last).abs() <= whole.abs() * 0.03 + 2e-2, "{word} at {ms}: {}", now - last);
            assert!(ms < 1_500 || (now - to).abs() < 0.9, "{word} at {ms}: {now} of {to}");
            last = now;
        }
    }
}

#[test]
fn a_tap_goes_back_a_paragraph_and_following_goes_on_from_there() {
    let text = SPEECH.repeat(3);
    let mut rig = offered(&text);
    rig.press();
    rig.say(follow(Follow::Hears, 36));
    rig.go(1_500);
    rig.input(AppInput::TempleTap);
    let to = rig.app.goal();
    // Sent before the phone knew of the tap.
    rig.go(100);
    rig.say(follow(Follow::Hears, 37));
    rig.go(1_500);
    assert_eq!((rig.app.goal(), rig.app.following()), (to, Some(true)));
    let told = *rig.told.last().unwrap();
    assert!(told.following && told.word < 30, "{told:?}");
    rig.say(follow(Follow::Hears, told.word as usize + 6));
    rig.go(1_500);
    assert!(rig.app.goal() > to && rig.app.goal() < to + 3);
}

#[test]
fn the_phone_starts_it_ends_it_and_says_why_it_cannot() {
    let mut rig = Rig::reading(SPEECH);
    rig.sys.ble_connected = true;
    rig.go(50);
    // Picked in Lens.
    rig.say(follow(Follow::Begin, 0));
    rig.go(50);
    assert!(rig.app.following() == Some(false) && rig.told.last().unwrap().following);
    let last = SPEECH.split_whitespace().count();
    rig.say(follow(Follow::Hears, last));
    rig.go(3_000);
    assert!(rig.app.ended());
    rig.say(follow(Follow::Done, last));
    rig.go(50);
    assert_eq!(state(&rig), (None, false, None), "the end has its own words");
    assert!(!rig.told.last().unwrap().following);
    rig.press();
    rig.go(1_000);
    assert_eq!(rig.line(), 0);
    rig.press();
    assert_eq!(rig.app.following(), Some(false));
    rig.say(follow(Follow::Paused, 0));
    rig.go(50);
    assert_eq!(state(&rig), (None, false, Some("Listening is paused  \u{b7}  press: scroll")));
    rig.press();
    assert!(rig.app.running());
    rig.press();
    rig.say(follow(Follow::Off, 0));
    assert_eq!(rig.app.sign(), None);
    // Asked where it is; and of another script, nothing.
    let count = rig.told.len();
    rig.say(PrompterMessage::Follow { slot: 0, how: Follow::Waits, lines: false, word: 0, pace: 0 });
    rig.go(50);
    assert_eq!(rig.told.len(), count + 1);
    rig.say(PrompterMessage::Follow { slot: 2, how: Follow::Begin, lines: false, word: 0, pace: 0 });
    assert_eq!((rig.app.following(), rig.app.voice.can), (None, false));
}

#[test]
fn a_page_left_is_told_once_and_only_to_a_phone_that_follows() {
    let mut rig = Rig::reading(SPEECH);
    rig.app.on_exit();
    assert_eq!(rig.app.farewell(), None, "to an older Lens, nothing new");
    let mut rig = offered(SPEECH);
    rig.press();
    rig.app.on_exit();
    assert_eq!(rig.app.farewell().map(|place| (place.slot, place.following)), Some((0, false)));
    assert_eq!(rig.app.farewell(), None);
    rig.app.on_enter(&rig.sys);
    rig.press();
    rig.go(50);
    assert_eq!((rig.app.following(), rig.app.voice.can, rig.app.farewell()), (None, false, None));
    // By hand with an old Lens the crown is what it was.
    rig.press();
    assert!(rig.app.running());
}

// --- One line at a time ---------------------------------------------------------------------------

fn by_line(how: Follow, word: usize) -> PrompterMessage {
    PrompterMessage::Follow { slot: 1, how, lines: true, word: word as u16, pace: 0 }
}

/// Open, offered, and following from the first line.
fn by_lines(text: &str) -> Rig {
    let mut rig = Rig::reading(text);
    rig.sys.ble_connected = true;
    rig.go(50);
    rig.say(by_line(Follow::Waits, 0));
    assert_eq!(rig.app.sign(), Some("Paused  \u{b7}  press: go on"));
    rig.press();
    rig.go(50);
    rig
}

#[test]
fn a_line_gives_way_to_the_next_only_when_its_last_word_has_been_said() {
    let mut rig = by_lines(SPEECH);
    let count = SPEECH.split_whitespace().count();
    for word in 0..count {
        rig.say(by_line(Follow::Hears, word));
        rig.go(1_200);
        let line = rig.line();
        let begins = rig.app.word_at(line) as usize;
        let words = rig.app.line().1.split_whitespace().count();
        assert!((begins..begins + words).contains(&word), "word {word} is not in line {line}");
        assert_eq!(rig.app.position(), line as f32 + 0.5, "a line stands in its place");
    }
    rig.say(by_line(Follow::Hears, count));
    rig.go(1_200);
    assert!(rig.app.ended());
}

#[test]
fn it_never_runs_ahead_whatever_the_time() {
    let mut rig = by_lines(SPEECH);
    // The line has six words and five are said; then talk that is not in the script, for ten minutes.
    rig.say(by_line(Follow::Hears, 5));
    rig.go(1_000);
    let (at, was) = (rig.app.position(), rig.line());
    rig.say(by_line(Follow::Waits, 5));
    rig.go(600_000);
    assert_eq!((rig.app.position(), rig.line(), rig.app.look_in_ms()), (at, was, None), "and nothing is drawn");
    // From Lens, or opened to scroll before the phone said how, nothing scrolls either.
    rig.say(PrompterMessage::Run(true));
    rig.go(5_000);
    assert_eq!((rig.app.running(), rig.app.position()), (false, at));
    rig.say(PrompterMessage::Show { slot: 1, run: true });
    rig.go(100);
    rig.say(by_line(Follow::Off, 0));
    rig.go(10_000);
    assert_eq!((rig.app.running(), rig.app.sign()), (false, Some("By hand  \u{b7}  press: next line")));
}

#[test]
fn a_line_with_only_its_last_word_not_made_out_is_said_when_the_wearer_rests() {
    let mut rig = by_lines(SPEECH);
    assert_eq!(rig.app.line().1, "Good evening, and thank you all");
    rig.say(by_line(Follow::Hears, 4));
    rig.say(by_line(Follow::Rests, 4));
    rig.go(1_200);
    assert_eq!(rig.line(), 0, "two are missing");
    rig.say(by_line(Follow::Hears, 5));
    rig.say(by_line(Follow::Rests, 5));
    rig.go(1_200);
    assert_eq!(rig.line(), 1);
    // The same word again does not take it back, nor does another rest take it on.
    rig.say(by_line(Follow::Hears, 5));
    rig.say(by_line(Follow::Rests, 5));
    rig.go(1_200);
    assert_eq!(rig.line(), 1);
    // "this one." is too short for that.
    rig.say(by_line(Follow::Hears, 14));
    rig.say(by_line(Follow::Rests, 14));
    rig.go(1_200);
    assert_eq!(rig.app.line().1, "this one.");
}

#[test]
fn a_turn_is_a_line_and_following_goes_on_from_there_and_a_press_pauses() {
    let mut rig = by_lines(SPEECH);
    rig.say(by_line(Follow::Hears, 7));
    rig.go(1_200);
    assert_eq!(rig.line(), 1);
    for (steps, want) in [(1, 2), (-1, 1), (-1, 0)] {
        rig.turn(steps);
        rig.go(100);
        // Sent before the phone knew.
        rig.say(by_line(Follow::Hears, 8));
        rig.go(1_200);
        assert_eq!((rig.line(), rig.app.following().is_some()), (want, true));
        let told = rig.told.last().unwrap();
        assert_eq!((told.following, told.word), (true, rig.app.word_at(want)));
    }
    rig.press();
    rig.say(by_line(Follow::Hears, 12));
    rig.go(1_200);
    assert_eq!((rig.line(), state(&rig)), (0, (None, false, Some("Paused  \u{b7}  press: go on"))));
    rig.turn(1);
    rig.go(1_200);
    assert_eq!((rig.line(), rig.app.following()), (1, None));
    rig.press();
    assert_eq!(rig.app.following(), Some(false));
    // The phone goes, or listening is paused: a press is the next line, and still nothing scrolls.
    rig.say(by_line(Follow::Paused, 0));
    assert_eq!(rig.app.sign(), Some("Listening is paused  \u{b7}  press: next line"));
    rig.press();
    rig.go(1_200);
    assert_eq!((rig.line(), rig.app.running()), (2, false));
}

/// The page looks at the bytes of each line alone, not at the whole script for each frame.
#[test]
fn a_line_by_itself_is_the_same_as_out_of_the_whole_script() {
    let long = "Zo\u{eb} et Fran\u{e7}ois ont mang\u{e9} \u{e0} No\u{eb}l, \u{fc}ber \u{c4}pfel. \u{4e2d}\u{6587}\n \n\n  Then more.\n".repeat(60);
    let many = "a\n".repeat(super::wrap::MAX_LINES + 40) + "the end";
    for text in [SPEECH, long.as_str(), many.as_str(), "One", "One\n\n\n"] {
        let rig = Rig::reading(text);
        assert!(!rig.app.lines.is_empty());
        for at in 0..rig.app.lines.len() {
            assert_eq!(rig.app.words_of(at), rig.app.lines.line(rig.app.text(), at), "line {at}");
        }
    }
}
