#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! The teleprompter (`AppId::Prompter`): scripts written on the phone, kept on the glasses and read
//! from them with the phone away.
//!
//! - The line to read stands still a little above the middle, at peak brightness; the one after it is
//!   dimmer, the others dimmer again. The text moves under it.
//! - **Scrolling**: the text goes by itself at so many words a minute. A step of the crown is ten more
//!   or fewer. **By hand** (paused, and how a script opens): a step of the crown is one line. A press
//!   goes from one to the other, a tap goes back a paragraph in either.
//! - **Following the voice**, while the phone offers it ([`Follow`]): the text keeps the word being said
//!   on the line to read, moves on at the wearer's own pace between two words from the phone, and
//!   stands still when none come. A turn or a press of the crown is by hand again, and stays so until
//!   the next press, which then follows instead of scrolling.
//! - **One line at a time**, if the phone asks for that when it offers to follow: the line to say is
//!   large and alone, with the one after it small below. It gives way to the next only once it has been
//!   said, never by the clock. A turn is a line either way and following goes on from there; a press
//!   pauses. Without the phone, a press is the next line.
//! - Nothing jumps. The page has a place it is to be at ([`PrompterApp::to`]), which scrolling moves
//!   evenly and a step, a tap or a word from the phone moves at once; what is drawn follows that
//!   through a filter, so starts, stops, changes of speed and moves of any length all glide. This is
//!   so with the setting Motion at Reduced too: gliding is what this page is for.
//! - The head does nothing here.
//! - A frame is asked for only when the text has moved by a whole pixel (two when it is fast), so
//!   the usual 130 words a minute take about 19 frames a second.
//!
//! The scripts themselves are the [`desk`]'s; the page takes the list and the open script from it
//! with [`PrompterApp::look`] and [`PrompterApp::load`].

use core::fmt::Write;

use heapless::String;
// Not `f32::clamp`: its panic brings the printing of floating-point numbers with it, 16 KB.
use io_local_anim::{DefaultAnimBank, clamp};
use io_local_app_sdk::tilt::part;
use io_local_app_sdk::{AppCapabilities, AppId, AppInput, IoLocalApp, ShellCmd, ShellCmdQueue, SystemSnapshot};
use io_local_layout::link::Keep;
use io_local_protocol::{AppPayload, Follow, PrompterMessage, PrompterWhere};
use io_local_ui::{
    HitTable, MenuIcon, RenderBackend, StateHasher, StereoPainter, TextAlign, VIEWPORT_CX, draw_menu_icon, draw_round_brackets, luma,
};

pub mod desk;
pub mod wrap;

use desk::{Desk, FASTEST, List, MAX_TEXT, PAGE, SCRIPTS, SLOWEST};
use wrap::{Lines, SIZE};

/// The key-content column, and the pixels from one line to the next.
const LEFT: f32 = 56.0;
const RIGHT: f32 = 484.0;
pub const PITCH: f32 = 40.0;
/// Where the middle of the line to read rests, and where the text has faded out above and below.
const READ_Y: f32 = 72.0;
const TOP_Y: f32 = 4.0;
const FOOT_Y: f32 = 192.0;
const RAIL_Y: f32 = 197.0;
const HINT_Y: f32 = 210.0;

/// Each of the two stages of the filter between where the page is to be and where it is drawn: a
/// line's step takes about half a second.
const TAU_S: f32 = 0.11;
/// Two frames are at least this far apart, and the text moves one pixel from one to the next until
/// it is this fast, and then two.
const FRAME_MS: f32 = 20.0;
const TWO_PX_FROM: f32 = 30.0;
/// The new speed is shown this long.
const SPEED_SHOWN_MS: u32 = 2_000;
/// Started from the phone, the text waits this long before it moves.
const LEAD_MS: u32 = 3_000;
/// By hand, the display stays on this long after the last thing done.
const HAND_AWAKE_MS: u32 = 180_000;
/// How gently the text goes after the voice: a skipped sentence takes a little over a second.
const VOICE_TAU_S: f32 = 0.3;
/// One line at a time: its size, where its one or two rows are, and the line after it.
const BIG: u8 = 40;
const BIG_Y: f32 = 84.0;
const BIG_ROW: f32 = 48.0;
const AFTER_Y: f32 = 164.0;
const AFTER: u8 = 20;
/// The text goes on at the wearer's pace for this long after a word from the phone.
const VOICE_ON_MS: u32 = 1_000;
/// After a tap, words the phone sent before it knew of that are passed over.
const TAP_MS: u32 = 1_000;
/// The display was off, or the glasses busy, for longer than this: scrolling does not go on by itself.
const AWAY_MS: u32 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    List,
    /// The script is being read from the storage chip, this many pages so far.
    Loading(u8),
    Unreadable,
    Page,
}

/// See the crate. All zeros when new: the firmware can then clear its room, and needs neither a
/// copy in the flash nor 18 KB of stack.
#[derive(Debug, Clone)]
pub struct PrompterApp {
    list: List,
    /// The desk's count of changes when the list was taken from it.
    seen: Option<u8>,
    selected: u8,
    phase: Phase,
    /// The open script, and its checksum: sent again, it is another.
    slot: u8,
    crc: u32,
    text: [u8; MAX_TEXT],
    len: u16,
    lines: Lines,
    /// Where each script was left, as a byte of its text.
    left_at: [u16; SCRIPTS],
    /// Lines are counted from 0, and n + 0.5 is the middle of line n. Where the page is to be, the
    /// filter's first stage, and where it is drawn.
    to: f32,
    mid: f32,
    at: f32,
    running: bool,
    wpm: u16,
    /// What there is to say after the line being read, in letters, and the line that is for.
    rest: (u32, usize),
    /// The clock, as of the last tick or input; and by it, until when things are so.
    now: u32,
    ticked: u32,
    touched: u32,
    speed_until: Option<u32>,
    lead_until: Option<u32>,
    /// Opened where it was left, and nothing done since.
    resumed: bool,
    /// How things were before the last input, if that was a press.
    before: (Phase, bool, f32, bool),
    pressed: bool,
    front: bool,
    /// The phone wants this script open (1 to 8; 0 none), and running or not.
    wanted: u8,
    wanted_run: bool,
    tell: bool,
    /// The speed is not the one that is kept.
    keep_speed: bool,
    voice: Voice,
}

/// Following the wearer's voice, as things stand for the open script.
#[derive(Debug, Clone, Copy)]
struct Voice {
    /// The phone can follow, or cannot because listening is paused.
    can: bool,
    paused: bool,
    /// One line at a time.
    lines: bool,
    /// The phone is out of reach.
    away: bool,
    /// The page follows, and the phone hears the script being read.
    on: bool,
    hears: bool,
    /// Where the voice is, as [`PrompterApp::to`], when the phone said so, and at how many words a minute.
    aim: f32,
    /// The last word from the phone. The page may be a little past it by then, and waits there: it goes
    /// back only when the phone does, which is when something is read again.
    word: u16,
    back: bool,
    at: u32,
    pace: u8,
    tap_until: Option<u32>,
    /// The phone still has to be told that the script was closed.
    left: bool,
}

impl Voice {
    const NONE: Self = Self { can: false, paused: false, lines: false, away: false, on: false, hears: false, aim: 0.0, word: 0, back: false, at: 0, pace: 0, tap_until: None, left: false };
}

impl Default for PrompterApp {
    fn default() -> Self {
        Self::new()
    }
}

impl PrompterApp {
    pub const fn new() -> Self {
        Self {
            list: List::new(),
            seen: None,
            selected: 0,
            phase: Phase::List,
            slot: 0,
            crc: 0,
            text: [0; MAX_TEXT],
            len: 0,
            lines: Lines::new(),
            left_at: [0; SCRIPTS],
            to: 0.0,
            mid: 0.0,
            at: 0.0,
            running: false,
            wpm: 0,
            rest: (0, 0),
            now: 0,
            ticked: 0,
            touched: 0,
            speed_until: None,
            lead_until: None,
            resumed: false,
            before: (Phase::List, false, 0.0, false),
            pressed: false,
            front: false,
            wanted: 0,
            wanted_run: false,
            tell: false,
            keep_speed: false,
            voice: Voice::NONE,
        }
    }

    // --- What the glasses' own tools and tests read -------------------------------------------

    pub fn in_front(&self) -> bool {
        self.front
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// It follows the wearer's voice, and hears it now.
    pub fn following(&self) -> Option<bool> {
        self.voice.on.then_some(self.voice.hears)
    }

    pub fn wpm(&self) -> u16 {
        self.wpm
    }

    /// The line to read, counted from 0, and its words.
    pub fn line(&self) -> (usize, &str) {
        let line = self.reading();
        (line, self.lines.line(self.text(), line))
    }

    /// Where the page is drawn, in lines.
    pub fn position(&self) -> f32 {
        self.at
    }

    /// The script that is open, 1 to 8.
    pub fn open_slot(&self) -> Option<u8> {
        (self.phase == Phase::Page).then_some(self.slot + 1)
    }

    /// The names in the list and which one is chosen.
    pub fn listed(&self) -> impl Iterator<Item = (&str, bool)> {
        self.list.scripts.iter().zip(0u8..).filter(|(script, _)| script.len > 0).map(|(script, slot)| (script.name.as_str(), slot == self.selected))
    }

    /// Once after a script the phone followed, or could have, was closed: what to tell it. The page
    /// itself has no way to by then.
    pub fn farewell(&mut self) -> Option<PrompterWhere> {
        core::mem::take(&mut self.voice.left).then_some(PrompterWhere { slot: 0, running: false, ended: false, following: false, wpm: self.wpm, word: 0 })
    }

    // --- The scripts --------------------------------------------------------------------------

    /// Each round of the display's loop: the list, if it is another, and the speed to be kept.
    pub fn look(&mut self, desk: &mut Desk) {
        if self.keep_speed && !self.running && desk.keep_speed(self.wpm) {
            self.keep_speed = false;
        }
        if self.seen == Some(desk.changes()) {
            return;
        }
        self.seen = Some(desk.changes());
        for (slot, script) in desk.list().scripts.iter().enumerate() {
            if script.crc != self.list.scripts[slot].crc {
                self.left_at[slot] = 0;
            }
        }
        self.list.clone_from(desk.list());
        if !self.keep_speed {
            self.wpm = self.list.speed();
        }
        self.choose(0);
        if self.phase != Phase::List && self.list.get(self.slot).is_none_or(|script| script.crc != self.crc) {
            // The one on the display was changed or deleted on the phone.
            self.to_list();
            if self.list.get(self.slot).is_some() {
                self.open(self.slot);
            }
        }
        if self.wanted != 0 && self.front {
            self.open(self.wanted - 1);
        }
    }

    /// Whether [`Self::load`] is to be called.
    pub fn loads(&self) -> bool {
        matches!(self.phase, Phase::Loading(_))
    }

    /// One page of the open script from the storage chip.
    pub fn load(&mut self, desk: &Desk, keep: &mut impl Keep) {
        let Phase::Loading(page) = self.phase else { return };
        let Some(script) = self.list.get(self.slot) else { return self.to_list() };
        let (len, crc) = (script.len as usize, script.crc);
        let from = page as usize * PAGE;
        let got = self.text.get_mut(from..from + PAGE).and_then(|room| room.try_into().ok()).and_then(|room| desk.read(keep, self.slot, page as usize, room));
        if got != Some((len - from).min(PAGE)) {
            self.phase = Phase::Unreadable;
            return;
        }
        if from + PAGE < len {
            self.phase = Phase::Loading(page + 1);
            return;
        }
        self.len = len as u16;
        if desk::crc(0, &self.text[..len]) != crc || core::str::from_utf8(&self.text[..len]).is_err() {
            self.phase = Phase::Unreadable;
            return;
        }
        self.show();
    }

    fn text(&self) -> &str {
        core::str::from_utf8(&self.text[..self.len as usize]).unwrap_or("")
    }

    /// The words of a line. Only its own bytes are looked at: the whole script is too long for each frame.
    fn words_of(&self, line: usize) -> &str {
        let end = if line + 1 < self.lines.len() { self.lines.start(line + 1) } else { self.len as usize };
        let bytes = self.text[..self.len as usize].get(self.lines.start(line)..end).unwrap_or(&[]);
        let bytes = bytes.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
        core::str::from_utf8(bytes).unwrap_or("").trim_end()
    }

    /// The script is here: it is set in lines, and opens where it was left.
    fn show(&mut self) {
        // Not through `text`, which would hold all of `self`.
        self.lines.set(core::str::from_utf8(&self.text[..self.len as usize]).unwrap_or(""));
        self.phase = Phase::Page;
        self.crc = self.list.scripts[self.slot as usize].crc;
        let line = self.lines.of(self.left_at[self.slot as usize] as usize);
        self.to = line as f32 + 0.5;
        (self.mid, self.at) = (self.to, self.to);
        self.resumed = line > 0;
        self.rest = (0, usize::MAX);
        self.count();
        self.tell = true;
        if core::mem::take(&mut self.wanted) != 0 && self.wanted_run {
            self.lead_until = Some(self.now.wrapping_add(LEAD_MS));
        }
    }

    fn open(&mut self, slot: u8) {
        self.stop();
        self.mute();
        self.lead_until = None;
        self.speed_until = None;
        self.touched = self.now;
        if self.list.get(slot).is_none() {
            self.wanted = 0;
            return self.to_list();
        }
        (self.slot, self.selected) = (slot, slot);
        self.phase = Phase::Loading(0);
    }

    fn to_list(&mut self) {
        self.phase = Phase::List;
        self.mute();
        self.running = false;
        self.lead_until = None;
        self.len = 0;
        self.lines.clear();
    }

    /// The scrolling ends, and where it was is remembered.
    fn stop(&mut self) {
        self.running = false;
        if self.phase == Phase::Page {
            self.left_at[self.slot as usize] = if self.ended() { 0 } else { self.lines.start(self.goal()) as u16 };
        }
    }

    /// The script `steps` further down the list, empty places passed over.
    fn choose(&mut self, steps: i16) {
        let mut have = [0u8; SCRIPTS];
        let mut count = 0;
        for slot in 0..SCRIPTS as u8 {
            if self.list.get(slot).is_some() {
                have[count] = slot;
                count += 1;
            }
        }
        let at = have[..count].iter().position(|slot| *slot >= self.selected).unwrap_or(count.saturating_sub(1));
        self.selected = have[(at as i32 + steps as i32).clamp(0, count.saturating_sub(1) as i32) as usize];
    }

    // --- The page -----------------------------------------------------------------------------

    /// The line the page is going to.
    #[inline(never)]
    fn goal(&self) -> usize {
        (self.to as usize).min(self.lines.len().saturating_sub(1))
    }

    /// The line drawn as the one to read: in the gap between two paragraphs, the one after it.
    #[inline(never)]
    fn reading(&self) -> usize {
        self.spoken((self.at.max(0.0) as usize).min(self.lines.len().saturating_sub(1)))
    }

    /// This line, or the next if it is a blank one: no text ends with one, and no two are together.
    fn spoken(&self, line: usize) -> usize {
        line + self.lines.is_blank(line) as usize
    }

    /// The line `steps` lines with words on from this one.
    fn along(&self, mut line: usize, steps: i16) -> usize {
        for _ in 0..steps.unsigned_abs() {
            let next = if steps > 0 { line + 1 } else { line.saturating_sub(1) };
            if next >= self.lines.len() || next == line {
                break;
            }
            line = if self.lines.is_blank(next) { if steps > 0 { next + 1 } else { next - 1 } } else { next };
        }
        line
    }

    #[inline(never)]
    fn end(&self) -> f32 {
        self.lines.len() as f32 - 0.5
    }

    fn ended(&self) -> bool {
        self.to >= self.end() - 0.001 && self.lines.len() > 1
    }

    /// Letters a second: a word is five and a space.
    fn pace(&self) -> f32 {
        let wpm = if self.voice.on && self.voice.pace != 0 { self.voice.pace as u16 } else { self.wpm };
        wpm as f32 * 0.1
    }

    fn weight(&self, line: usize) -> u32 {
        self.lines.weight(line, self.len as usize)
    }

    /// Keeps [`Self::rest`] in step.
    fn count(&mut self) {
        let line = self.goal();
        if self.rest.1 != line {
            self.rest = ((line + 1..self.lines.len()).map(|line| self.weight(line)).sum(), line);
        }
    }

    fn seconds_left(&self) -> u32 {
        let of_line = clamp(self.goal() as f32 + 1.0 - self.to, 0.0, 1.0);
        ((self.rest.0 as f32 + self.weight(self.goal()) as f32 * of_line) / self.pace()) as u32
    }

    /// Goes to the middle of a line.
    #[inline(never)]
    fn go(&mut self, line: usize) {
        self.to = (line as f32 + 0.5).min(self.end()).max(0.5);
    }

    /// Starts or stops scrolling.
    fn run(&mut self, on: bool) {
        self.lead_until = None;
        self.speed_until = None;
        self.voice.on = false;
        // One line at a time, nothing goes by the clock.
        if on && !self.ended() && !self.voice.lines {
            self.running = true;
        } else {
            self.stop();
        }
        self.tell = true;
    }

    /// The first word of a line, counted from 0.
    fn word_at(&self, line: usize) -> u16 {
        self.text().get(..self.lines.start(line)).unwrap_or("").split_ascii_whitespace().count() as u16
    }

    /// Where a word is: in its line, as far into it as the word is.
    fn place(&self, word: u16) -> Option<f32> {
        let text = self.text();
        let word = text.split_ascii_whitespace().nth(word as usize)?;
        let at = word.as_ptr() as usize - text.as_ptr() as usize;
        let line = self.lines.of(at);
        let part = (at - self.lines.start(line)) as f32 / self.weight(line) as f32;
        Some(clamp(line as f32 + part.min(0.99), 0.5, self.end().max(0.5)))
    }

    // --- The voice ----------------------------------------------------------------------------

    /// The script is closed: nothing is followed, and nothing on offer until the phone says so again.
    #[inline(never)]
    fn mute(&mut self) {
        self.voice = Voice { left: self.voice.left || self.voice.can, ..Voice::NONE };
    }

    /// The page follows from where it is.
    fn follow(&mut self) {
        self.running = false;
        (self.lead_until, self.speed_until) = (None, None);
        self.voice = Voice { can: true, on: true, lines: self.voice.lines, aim: self.to, ..Voice::NONE };
        self.tell = true;
    }

    #[inline(never)]
    fn step(&mut self, lines: i16) {
        self.go(self.along(self.spoken(self.goal()), lines));
    }

    /// The wearer went elsewhere by hand: the phone is told, and following goes on from there.
    #[inline(never)]
    fn went(&mut self) {
        self.tell = true;
        if self.voice.on {
            self.voice = Voice { aim: self.to, word: 0, back: false, hears: false, tap_until: Some(self.now.wrapping_add(TAP_MS)), ..self.voice };
        }
    }

    /// What the phone says of the open script.
    fn heard(&mut self, how: Follow, lines: bool, word: u16, pace: u8) {
        let was = self.voice.on;
        self.voice.lines = lines;
        if lines && (self.running || self.lead_until.is_some()) {
            self.run(false);
        }
        self.voice.can = !matches!(how, Follow::Off | Follow::Paused);
        self.voice.paused = how == Follow::Paused;
        self.voice.hears = matches!(how, Follow::Hears | Follow::Rests);
        match how {
            Follow::Waits => {}
            Follow::Begin if was => {}
            Follow::Begin => self.follow(),
            Follow::Hears | Follow::Rests if was && lines => {
                self.touched = self.now;
                // The same word again moves nothing: the wearer may be on the next line by a rest or by hand.
                if self.voice.tap_until.is_none() && (word != self.voice.word || how == Follow::Rests) {
                    self.voice.word = word;
                    self.say_line(word, how == Follow::Rests);
                }
            }
            Follow::Hears if was => {
                self.touched = self.now;
                if self.voice.tap_until.is_none() {
                    self.voice.aim = self.place(word).unwrap_or(self.end());
                    self.voice.back = word < self.voice.word;
                    self.voice.word = word;
                    self.voice.pace = pace.min(FASTEST.min(255) as u8);
                    self.voice.at = self.now;
                }
            }
            Follow::Hears | Follow::Rests => {}
            Follow::Off | Follow::Paused | Follow::Done => {
                self.voice.on = false;
                self.tell |= was;
            }
        }
    }

    /// One line at a time: the line of the word that is said next. That is the next line only when the
    /// last word of this one has been said, or all but that one of three or more and the wearer rests.
    fn say_line(&mut self, word: u16, rests: bool) {
        let Some(at) = self.place(word) else { return self.go(self.lines.len()) };
        let mut line = at as usize;
        if rests {
            if line != self.goal() {
                return;
            }
            let next = self.along(line, 1);
            if word + 1 == self.word_at(next) && word >= self.word_at(line) + 2 {
                line = next;
            }
        }
        self.go(line);
        self.voice.aim = self.to;
    }

    /// The voice is ahead of the page, or still on its way.
    fn gliding(&self) -> bool {
        self.voice.on && (self.on_its_way() || libm::fabsf(self.to_go()) > 0.01)
    }

    /// Lines from where the page is to be to where the voice is.
    #[inline(never)]
    fn to_go(&self) -> f32 {
        let lines = self.voice.aim - self.to;
        if self.voice.back { lines } else { lines.max(0.0) }
    }

    fn on_its_way(&self) -> bool {
        self.voice.hears && self.voice.pace != 0 && self.voice.aim < self.end() && self.now.wrapping_sub(self.voice.at) < VOICE_ON_MS
    }

    /// What the bottom line says of it, if anything.
    #[inline(never)]
    fn sign(&self) -> Option<&'static str> {
        Some(match self.voice {
            Voice { on: true, away: true, lines: true, .. } => "Phone away",
            Voice { on: true, away: true, .. } => "Phone away  \u{b7}  turn: by hand",
            Voice { on: true, hears: true, .. } => "Following your voice",
            Voice { on: true, .. } => "Waiting for your voice",
            _ if self.running || self.ended() || self.lead_until.is_some() => return None,
            Voice { paused: true, lines: true, .. } => "Listening is paused  \u{b7}  press: next line",
            Voice { lines: true, can: true, away: false, .. } => "Paused  \u{b7}  press: go on",
            Voice { lines: true, .. } => "By hand  \u{b7}  press: next line",
            Voice { paused: true, .. } => "Listening is paused  \u{b7}  press: scroll",
            Voice { can: true, away: true, .. } => return None,
            Voice { can: true, .. } if self.resumed => "Press: follow  \u{b7}  tap: from the start",
            Voice { can: true, .. } => "By hand  \u{b7}  press: follow my voice",
            _ => return None,
        })
    }

    /// Pixels a second that the page is moving at now.
    fn px_per_s(&self) -> f32 {
        libm::fabsf(self.mid - self.at) / TAU_S * PITCH
    }

    /// Where the page is drawn, in pixels. One, or two when it is fast, from frame to frame.
    fn pixel(&self) -> i32 {
        let px = libm::floorf(self.at * PITCH) as i32;
        if self.running && self.px_per_s() > TWO_PX_FROM { px & !1 } else { px }
    }

    /// How soon the page must be ticked again.
    pub fn look_in_ms(&self) -> Option<u32> {
        match self.phase {
            Phase::Loading(_) => return Some(16),
            Phase::Page => {}
            _ => return None,
        }
        let until = |at: Option<u32>| at.map(|at| at.wrapping_sub(self.now).clamp(16, 1_000));
        let speed = self.px_per_s();
        let moving = (speed > 0.5 || self.running || self.gliding()).then(|| {
            let step = if self.running && speed > TWO_PX_FROM { 2.0 } else { 1.0 };
            clamp(step * 1_000.0 / speed.max(1.0), FRAME_MS, 100.0) as u32
        });
        [moving, until(self.speed_until), until(self.lead_until), until(self.voice.tap_until)].into_iter().flatten().min()
    }

    fn seconds(&self, script_len: u16) -> u32 {
        (script_len as f32 / (self.wpm.max(SLOWEST) as f32 * 0.1)) as u32
    }

    fn render_list<B: RenderBackend>(&self, p: &mut StereoPainter<'_, B>) {
        let count = self.listed().count();
        if count == 0 {
            draw_menu_icon(p, MenuIcon::Teleprompter, VIEWPORT_CX, 62.0, 48.0, 2.4, luma::TEXT, 255);
            p.draw_text("No scripts yet", VIEWPORT_CX, 122.0, 22, luma::BRIGHT, 255, TextAlign::Center);
            p.draw_text("Write one in Lens: Glasses, Teleprompter", VIEWPORT_CX, 152.0, 16, luma::TEXT, 255, TextAlign::Center);
            p.draw_text("Hold: dashboard", VIEWPORT_CX, HINT_Y, 16, luma::TEXT, 255, TextAlign::Center);
            return;
        }
        // Three rows in view, the chosen one in the middle while there are more either way.
        let chosen = self.listed().position(|(_, on)| on).unwrap_or(0);
        let first = chosen.saturating_sub(1).min(count.saturating_sub(3));
        let scripts = self.list.scripts.iter().filter(|script| script.len > 0);
        for (row, script) in scripts.enumerate().skip(first).take(3) {
            let y = 38.0 + 58.0 * (row - first) as f32;
            let (tone, size) = if row == chosen { (luma::BRIGHT, 22) } else { (luma::TEXT, 19) };
            // A name too long for its row loses its end.
            let mut name = script.name.as_str();
            while p.measure_text(name, size).0 > 264.0 {
                name = &name[..name.floor_char_boundary(name.len() - 1)];
            }
            p.draw_text(name, 84.0, y, size, tone, 255, TextAlign::Left);
            p.draw_text(left_words(self.seconds(script.len)).as_str(), 440.0, y, 16, luma::TEXT, 255, TextAlign::Right);
            if row == chosen {
                draw_round_brackets(p, 64.0, y - 25.0, 460.0, y + 25.0, 10.0, 5.0, 2.0, luma::BRIGHT, 255);
            }
        }
        if count > 3 {
            for row in 0..count {
                let y = 96.0 + (row as f32 - (count - 1) as f32 * 0.5) * 12.0;
                let (r, tone) = if row == chosen { (3.5, luma::BRIGHT) } else { (2.2, luma::DIM) };
                p.fill_circle(480.0, y, r, tone, 255);
            }
        }
        p.draw_text("Press: open  \u{b7}  hold: dashboard", VIEWPORT_CX, HINT_Y, 16, luma::TEXT, 255, TextAlign::Center);
    }

    /// The line to say, in one row or two, and the one after it. While the page goes from one line to
    /// another the first fades out upwards and the next comes from below.
    fn render_line<B: RenderBackend>(&self, p: &mut StereoPainter<'_, B>, shift: f32) {
        let line = self.reading();
        let off = if self.lines.is_blank(self.at as usize) { -0.5 } else { self.at - line as f32 - 0.5 };
        let light = clamp(1.0 - 1.8 * libm::fabsf(off), 0.0, 1.0);
        let y = BIG_Y + shift - off * 24.0;
        let words = self.words_of(line);
        // Broken at the last space that lets the first row fit; one long word is set as on the page.
        let (mut first, mut rest, mut size) = (words, "", BIG);
        while p.measure_text(first, size).0 > RIGHT - LEFT {
            let Some(at) = first.bytes().rposition(|letter| letter == b' ') else {
                (first, rest, size) = (words, "", SIZE);
                break;
            };
            (first, rest) = (words.get(..at).unwrap_or(words), words.get(at + 1..).unwrap_or(""));
        }
        let up = if rest.is_empty() { 0.0 } else { BIG_ROW * 0.5 };
        let after = self.along(line, 1);
        let after = if after == line || shift >= 24.0 { "" } else { self.words_of(after) };
        for (row, y, size, full) in [(first, y - up, size, luma::BRIGHT), (rest, y + up, size, luma::BRIGHT), (after, y + AFTER_Y - BIG_Y, AFTER, luma::DIM)] {
            let tone = (full as f32 * light) as u8;
            if tone >= luma::FAINT / 2 {
                p.draw_text(row, LEFT, y, size, tone, 255, TextAlign::Left);
            }
        }
    }

    fn render_page<B: RenderBackend>(&self, p: &mut StereoPainter<'_, B>, covered: f32) {
        // Under a banner the page moves down by as much as the banner would hide of the line to read.
        let shift = (covered + 24.0 - READ_Y).max(0.0);
        let top = TOP_Y.max(covered + 4.0);
        let at = self.pixel() as f32;
        let reading = self.reading();
        // The last fifth of a line hands the brightness on to the next.
        let on = clamp((self.at - reading as f32 - 0.8) * 5.0, 0.0, 1.0);
        if self.voice.lines {
            self.render_line(p, shift);
        }
        let mut ahead = 0;
        let shown = if self.voice.lines { 0 } else { self.lines.len() };
        for line in reading.saturating_sub(3)..(reading + 6).min(shown) {
            if self.lines.is_blank(line) {
                continue;
            }
            let y = READ_Y + shift + (line as f32 + 0.5) * PITCH - at;
            let edge = clamp((y - top).min(FOOT_Y - y) / 22.0, 0.0, 1.0);
            ahead += (line >= reading) as u8;
            let tone = match ahead {
                1 => luma::lerp_luma(luma::BRIGHT, luma::DIM, on),
                2 => luma::lerp_luma(luma::TEXT, luma::BRIGHT, on),
                3 => luma::lerp_luma(luma::DIM, luma::TEXT, on),
                _ => luma::DIM,
            };
            let tone = (tone as f32 * edge) as u8;
            if tone >= luma::FAINT / 2 {
                p.draw_text(self.words_of(line), LEFT, y, SIZE, tone, 255, TextAlign::Left);
            }
        }
        // How far through, and what the crown and a press do now.
        let through = clamp(self.at / self.lines.len().max(1) as f32, 0.0, 1.0);
        p.stroke_line(LEFT, RAIL_Y, RIGHT, RAIL_Y, 2.0, true, luma::SUBTLE, 255);
        p.stroke_line(LEFT, RAIL_Y, LEFT + libm::roundf(through * (RIGHT - LEFT)), RAIL_Y, 2.0, true, luma::TEXT, 255);
        let mut said = String::<48>::new();
        let hint = if let Some(until) = self.lead_until {
            let _ = write!(said, "Starts in {}", until.wrapping_sub(self.now).div_ceil(1_000));
            said.as_str()
        } else if self.speed_until.is_some() {
            let _ = write!(said, "Scrolling  \u{b7}  {} words a minute", self.wpm);
            said.as_str()
        } else if let Some(sign) = self.sign() {
            sign
        } else if self.running {
            "Scrolling"
        } else if self.ended() {
            if self.lines.cut { "The rest is too long for the glasses" } else { "The end  \u{b7}  press: to the start" }
        } else if self.resumed {
            "Press: go on  \u{b7}  tap: from the start"
        } else {
            "By hand  \u{b7}  turn: a line  \u{b7}  press: scroll"
        };
        p.draw_text(hint, LEFT, HINT_Y, 16, luma::TEXT, 255, TextAlign::Left);
        if !self.ended() {
            let mut left = left_words(self.seconds_left());
            let _ = left.push_str(" left");
            p.draw_text(left.as_str(), RIGHT, HINT_Y, 16, luma::TEXT, 255, TextAlign::Right);
        }
    }
}

/// A time in so few steps that it does not draw the eye: whole minutes, and under one, tens of seconds.
fn left_words(seconds: u32) -> String<16> {
    let mut words = String::new();
    let _ = if seconds >= 60 { write!(words, "{} min", (seconds + 30) / 60) } else { write!(words, "{} s", (seconds / 10 + 1) * 10) };
    words
}

impl IoLocalApp for PrompterApp {
    fn id(&self) -> AppId {
        AppId::Prompter
    }

    fn capabilities(&self) -> AppCapabilities {
        AppCapabilities::default()
    }

    /// Everything a press does here can be taken back.
    fn press_stays(&self, _sys: &SystemSnapshot) -> bool {
        false
    }

    fn undo_press(&mut self) {
        let (phase, running, to, followed) = self.before;
        if !core::mem::take(&mut self.pressed) {
            return;
        }
        if phase == Phase::Page && self.phase == Phase::Page {
            self.to = to;
            self.running = running;
            if followed {
                self.follow();
            } else {
                self.voice.on = false;
            }
            self.tell = true;
        } else {
            self.to_list();
        }
    }

    /// While it scrolls, and by hand for some minutes after the last step.
    fn stays_awake(&self) -> bool {
        self.phase == Phase::Page && (self.running || self.lead_until.is_some() || self.now.wrapping_sub(self.touched) < HAND_AWAKE_MS)
    }

    fn on_enter(&mut self, sys: &SystemSnapshot) {
        self.front = true;
        (self.now, self.ticked, self.touched) = (sys.now_ms, sys.now_ms, sys.now_ms);
        self.to_list();
        if self.wanted != 0 {
            self.open(self.wanted - 1);
        }
    }

    fn on_exit(&mut self) {
        self.stop();
        self.front = false;
        self.wanted = 0;
        self.pressed = false;
        self.to_list();
    }

    fn on_input(&mut self, input: AppInput, sys: &SystemSnapshot, _anim: &mut DefaultAnimBank, _cmds: &mut ShellCmdQueue) {
        self.now = sys.now_ms;
        self.touched = self.now;
        self.before = (self.phase, self.running, self.to, self.voice.on);
        self.pressed = input == AppInput::CrownPress;
        match (self.phase, input) {
            (Phase::List, AppInput::CrownRotate(steps)) => self.choose(steps),
            (Phase::List, AppInput::CrownPress | AppInput::TempleTap) => self.open(self.selected),
            (Phase::Unreadable, AppInput::CrownPress | AppInput::TempleTap) => self.to_list(),
            (Phase::Page, AppInput::CrownRotate(steps)) if self.running => {
                self.wpm = (self.wpm as i32 + steps as i32 * 10).clamp(SLOWEST as i32, FASTEST as i32) as u16;
                self.speed_until = Some(self.now.wrapping_add(SPEED_SHOWN_MS));
                self.keep_speed = true;
            }
            (Phase::Page, AppInput::CrownRotate(steps)) => {
                self.lead_until = None;
                self.step(steps);
                // One line at a time, following goes on from the line turned to.
                if self.voice.on && self.voice.lines {
                    self.went();
                } else {
                    self.tell |= core::mem::take(&mut self.voice.on);
                }
            }
            // By hand from here, where it is.
            (Phase::Page, AppInput::CrownPress) if self.voice.on => self.run(false),
            (Phase::Page, AppInput::CrownPress) => {
                if self.ended() && !self.running {
                    self.go(0);
                } else if self.voice.can && sys.ble_connected && !self.running && self.lead_until.is_none() {
                    self.follow();
                } else if self.voice.lines {
                    self.step(1);
                } else {
                    self.run(!self.running && self.lead_until.is_none());
                }
            }
            (Phase::Page, AppInput::TempleTap) => {
                let line = if self.resumed { 0 } else { self.lines.back(self.goal()) };
                self.go(line);
                self.went();
            }
            _ => return,
        }
        self.resumed = false;
        self.count();
    }

    fn on_protocol(&mut self, payload: &AppPayload, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        let AppPayload::Prompter(message) = payload else { return };
        match *message {
            PrompterMessage::Show { slot, run } => {
                let slot = slot.wrapping_sub(1);
                // Folded, they stay dark.
                if self.list.get(slot).is_none() || !sys.temple_open {
                    return;
                }
                self.now = sys.now_ms;
                (self.wanted, self.wanted_run) = (slot + 1, run);
                // Opens the page if another is in front, and has the display on in any case.
                let _ = cmds.push(ShellCmd::OpenApp { app: AppId::Prompter, anchor: (VIEWPORT_CX, READ_Y) });
                if self.front {
                    self.open(slot);
                }
            }
            PrompterMessage::Run(on) if self.phase == Phase::Page && self.front => self.run(on),
            PrompterMessage::Place { slot, word } if self.open_slot() == Some(slot) => {
                self.touched = sys.now_ms;
                self.resumed = false;
                if let Some(to) = self.place(word) {
                    (self.to, self.voice.aim) = (to, to);
                }
                self.count();
            }
            PrompterMessage::Follow { slot: 0, .. } if self.open_slot().is_some() => self.tell = true,
            PrompterMessage::Follow { slot, how, lines, word, pace } if self.open_slot() == Some(slot) => {
                self.now = sys.now_ms;
                self.heard(how, lines, word, pace);
            }
            _ => {}
        }
    }

    fn tick(&mut self, dt_s: f32, sys: &SystemSnapshot, _anim: &mut DefaultAnimBank, cmds: &mut ShellCmdQueue) {
        self.now = sys.now_ms;
        let away = self.now.wrapping_sub(self.ticked) > AWAY_MS;
        self.ticked = self.now;
        self.voice.away = !sys.ble_connected;
        if self.phase != Phase::Page {
            return;
        }
        let past = |at: &Option<u32>| at.is_some_and(|at| at.wrapping_sub(sys.now_ms) as i32 <= 0);
        if past(&self.speed_until) {
            self.speed_until = None;
            self.tell = true;
        }
        if past(&self.voice.tap_until) {
            self.voice.tap_until = None;
        }
        if past(&self.lead_until) {
            self.run(true);
        }
        if away && self.running {
            self.run(false);
        }
        let mut left = clamp(dt_s, 0.0, 0.25);
        while left > 0.0 {
            let dt = left.min(0.02);
            left -= dt;
            if self.running {
                let line = self.goal();
                self.to += dt * self.pace() / self.weight(line) as f32;
                if self.to >= self.end() {
                    self.to = self.end();
                    self.touched = self.now;
                    self.run(false);
                }
            }
            if self.voice.on {
                if self.on_its_way() {
                    let line = (self.voice.aim as usize).min(self.lines.len().saturating_sub(1));
                    self.voice.aim = (self.voice.aim + dt * self.pace() / self.weight(line) as f32).min(self.end());
                }
                let lines = self.to_go();
                self.to += if libm::fabsf(lines) < 0.01 { lines } else { lines * part(dt, VOICE_TAU_S) };
            }
            self.mid += (self.to - self.mid) * part(dt, TAU_S);
            self.at += (self.mid - self.at) * part(dt, TAU_S);
        }
        if !self.running && !self.gliding() && libm::fabsf(self.to - self.mid) + libm::fabsf(self.mid - self.at) < 0.01 {
            (self.mid, self.at) = (self.to, self.to);
        }
        self.count();
        if core::mem::take(&mut self.tell) {
            let _ = cmds.push(ShellCmd::SendPrompter(PrompterWhere {
                slot: self.slot + 1,
                running: self.running,
                ended: self.ended(),
                following: self.voice.on,
                wpm: self.wpm,
                word: self.word_at(self.goal()),
            }));
        }
    }

    fn state_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u8(AppId::Prompter.as_u8());
        match self.phase {
            Phase::List => {
                hasher.write_u8(self.selected);
                hasher.write_u8(self.seen.unwrap_or(0));
                hasher.write_u16(self.wpm);
            }
            Phase::Loading(_) => hasher.write_u8(101),
            Phase::Unreadable => hasher.write_u8(102),
            Phase::Page => {
                hasher.write_i32(self.pixel());
                hasher.write_u8(103 + self.running as u8 + 2 * self.ended() as u8 + 4 * self.resumed as u8);
                hasher.write_u8(self.lead_until.map_or(0, |at| at.wrapping_sub(self.now).div_ceil(1_000) as u8));
                hasher.write_u16(self.speed_until.map_or(0, |_| self.wpm));
                let Voice { can, paused, lines, on, hears, away, .. } = self.voice;
                hasher.write_u8(can as u8 | (paused as u8) << 1 | (on as u8) << 2 | (hears as u8) << 3 | (away as u8) << 4 | (lines as u8) << 5);
                hasher.write_str(left_words(self.seconds_left()).as_str());
            }
        }
    }

    fn render<B: RenderBackend>(&mut self, painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot, _anim: &mut DefaultAnimBank, _hits: &mut HitTable<32>) {
        match self.phase {
            Phase::List => self.render_list(painter),
            Phase::Loading(_) => {}
            Phase::Unreadable => {
                painter.draw_text("This script cannot be read", VIEWPORT_CX, 96.0, 22, luma::BRIGHT, 255, TextAlign::Center);
                painter.draw_text("Send it again from Lens  \u{b7}  press: back", VIEWPORT_CX, 130.0, 16, luma::TEXT, 255, TextAlign::Center);
            }
            Phase::Page => self.render_page(painter, sys.covered_px as f32),
        }
    }
}

#[cfg(test)]
mod tests;
