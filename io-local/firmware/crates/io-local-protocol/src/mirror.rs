//! The mirror (`0xF1`, app tag `0x06`): while the wearer has switched it on in Lens, the glasses
//! send a copy of what they show, so that it can be watched and recorded on a desktop.
//!
//! **What is sent.** One eye, the logical 540 x 220 picture, 16 levels. Only rows that changed
//! since they were last sent, each in the short codes below; every [`KEY_EVERY_MS`] and when
//! asked, all of them. A frame that would be too long, or take too long to make, stops at a row
//! and the next goes on there.
//!
//! **Pace.** One frame at a time: while one is on its way no other is made, so a slow link means
//! fewer frames and never a queue.
//!
//! **Messages**, after [`HEAD`]. Readers pass over bytes they do not know at the end.
//!
//! | From | Bytes |
//! |---|---|
//! | phone | [`START`], minutes, frames a second at most |
//! | phone | [`STOP`]; [`KEY`]: all rows again; [`HERE`]: still watching, the answer to [`STATE`] |
//! | glasses | [`STATE`], on, why ([`Why`]), seconds left `u16`, frames a second, flags (1: the display is off), width `u16`, height `u16` |
//! | glasses | [`FRAME`], number `u16`, piece, flags ([`LAST`], [`WHOLE`], [`MORE`]), pictures passed over before it, then its part of the frame |
//!
//! **A frame** is a run of these, from the top row down:
//! - `0nnnnnnn`: n+1 rows are as they were
//! - `10nnnnnn`: n+1 rows, each the same as the row above it
//! - `11000000`: a row follows, as a run of these until it has 540 pixels:
//!   - `00nnnnnn`: n+1 black pixels; for n = 63 a byte m follows, and it is 64+m
//!   - `01nnnnnn`: the same, of pixels as in the row above
//!   - `10vvvvnn`: n+1 pixels of level v; for n = 3 a byte m follows, and it is 4+m
//!   - `11nnnnnn`: n+1 pixels follow, two to a byte, the left one in the high half
//!
//! A row refers to the one above it only if whoever has all frames since the last with [`WHOLE`]
//! has that one too.

use crate::PROTOCOL_VERSION;

/// What every message starts with.
pub const HEAD: [u8; 2] = [PROTOCOL_VERSION, 0x06];

pub const START: u8 = 0x01;
pub const STOP: u8 = 0x02;
pub const KEY: u8 = 0x03;
pub const HERE: u8 = 0x04;
pub const STATE: u8 = 0x81;
pub const FRAME: u8 = 0x82;

/// The last piece of its frame.
pub const LAST: u8 = 1;
/// The frame begins a sending of all rows: whoever joins begins here.
pub const WHOLE: u8 = 2;
/// The picture has rows this frame had no room for; they are in the next.
pub const MORE: u8 = 4;

pub const WIDTH: usize = 540;
pub const HEIGHT: usize = 220;
/// Two pixels to a byte.
pub const ROW: usize = WIDTH / 2;

/// The longest a frame may be, and the longest a row can come to (its raw bytes are 270).
pub const FRAME_MAX: usize = 4096;
const ROW_MAX: usize = 320;
/// What a piece starts with.
pub const PIECE_HEAD: usize = 8;

/// All rows are sent this often.
pub const KEY_EVERY_MS: u32 = 5_000;
/// The state is told this often, and Lens answers it; silent this long, Lens is gone.
pub const TELL_EVERY_MS: u32 = 5_000;
pub const SILENT_MS: u32 = 16_000;
/// From one part of a picture that has no room in one frame to the next.
const REST_AFTER_MS: u32 = 50;
pub const MINUTES_MAX: u8 = 15;
pub const FPS_MAX: u8 = 10;
/// The mirror ends under this battery level.
pub const BATTERY_MIN: u8 = 15;

/// Places in the link's queue of eight that the mirror leaves alone: they are the microphone
/// sound's. The four it may fill are also what makes the Bluetooth task ask for the quick
/// connection interval, so a busy mirror gets that.
const KEEP_FREE: usize = 4;

/// Whether a piece may be handed to the link: never while finished sound waits to go.
pub fn may_send(free: usize, sound_waits: bool) -> bool {
    !sound_waits && free > KEEP_FREE
}

/// Why the mirror is off.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The time chosen is over.
    Time = 1,
    /// Lens stopped it.
    Asked = 2,
    /// The phone went, or another connection took its place.
    Link = 3,
    /// Lens has not answered.
    Silent = 4,
    Folded = 5,
    /// Under [`BATTERY_MIN`], or not read yet.
    Battery = 6,
    /// Too hot or too cold to stay on.
    Heat = 7,
    /// The glasses have only just started.
    Early = 8,
    /// An update is being received.
    Update = 9,
}

/// From the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Start { minutes: u8, fps: u8 },
    Stop,
    Key,
    Here,
}

impl Ask {
    /// `None` for anything a later Lens may send that is not known here.
    pub fn read(payload: &[u8]) -> Option<Self> {
        match *payload.strip_prefix(&HEAD)? {
            [START, minutes, fps, ..] => Some(Self::Start { minutes: minutes.clamp(1, MINUTES_MAX), fps: fps.clamp(1, FPS_MAX) }),
            [STOP, ..] => Some(Self::Stop),
            [KEY, ..] => Some(Self::Key),
            [HERE, ..] => Some(Self::Here),
            _ => None,
        }
    }
}

/// How things stand around the mirror.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Around {
    pub ms: u32,
    /// The glasses have been running long enough for anything new to begin.
    pub settled: bool,
    /// The connection's number, or `None` with no phone listening.
    pub link: Option<u32>,
    pub update: bool,
    pub folded: bool,
    pub battery: Option<u8>,
    pub heat: bool,
    /// The display is off.
    pub dark: bool,
}

/// One frame's picture where the display keeps it: rows of [`ROW`] bytes, `stride` apart.
#[derive(Clone, Copy)]
pub struct Picture<'a> {
    pub bytes: &'a [u8],
    pub first: usize,
    pub stride: usize,
    /// Rows the picture was moved down by for that eye (`EyeFit`): undone here.
    pub down: i8,
}

impl<'a> Picture<'a> {
    fn row(&self, y: usize) -> &'a [u8] {
        let Some(kept) = y.checked_add_signed(self.down as isize).filter(|kept| *kept < HEIGHT) else {
            // Moved off the display. What was there is not known.
            return &[0; ROW];
        };
        let from = self.first + kept * self.stride;
        self.bytes.get(from..from + ROW).unwrap_or(&[])
    }
}

/// The room for the frame on its way, which is whoever has the mirror's: the same one is given to
/// [`Mirror::make`] and [`Mirror::piece`] each time. What it holds at first does not matter.
pub type Frame = [u8; FRAME_MAX];

/// The mirror, off until [`Mirror::start`].
pub struct Mirror {
    on: bool,
    dark: bool,
    fps: u8,
    link: u32,
    ends_ms: u32,
    heard_ms: u32,
    told_ms: u32,
    /// What was last sent of each row, as a number; 0: not known to whoever watches.
    rows: [u32; HEIGHT],
    /// Where the next frame begins: past the top if the last had no room for all.
    next_row: u8,
    want_key: bool,
    /// Drawn since the last frame was made: pictures, up to 255.
    drawn: u8,
    made_ms: u32,
    key_ms: u32,
    /// The frame on its way: its number, flags, length, how much has gone, and in how many pieces.
    number: u16,
    flags: u8,
    passed: u8,
    piece: u8,
    len: u16,
    gone: u16,
    pub count: Count,
}

/// What was done since the counts were last taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub frames: u16,
    pub bytes: u32,
    /// Pictures the display showed that were passed over.
    pub passed: u16,
}

impl Default for Mirror {
    fn default() -> Self {
        Self::new()
    }
}

impl Mirror {
    /// All zero, so that it takes no room in the image.
    pub const fn new() -> Self {
        Self {
            on: false,
            dark: false,
            fps: 0,
            link: 0,
            ends_ms: 0,
            heard_ms: 0,
            told_ms: 0,
            rows: [0; HEIGHT],
            next_row: 0,
            want_key: false,
            drawn: 0,
            made_ms: 0,
            key_ms: 0,
            number: 0,
            flags: 0,
            passed: 0,
            piece: 0,
            len: 0,
            gone: 0,
            count: Count { frames: 0, bytes: 0, passed: 0 },
        }
    }

    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// Why it must not run now.
    fn must_end(around: &Around) -> Option<Why> {
        if around.update {
            Some(Why::Update)
        } else if around.link.is_none() {
            Some(Why::Link)
        } else if around.folded {
            Some(Why::Folded)
        } else if around.heat {
            Some(Why::Heat)
        } else if around.battery.is_none_or(|level| level < BATTERY_MIN) {
            Some(Why::Battery)
        } else {
            None
        }
    }

    /// Lens switches it on; asked again while it is on, the time begins anew.
    pub fn start(&mut self, minutes: u8, fps: u8, around: &Around) -> Result<(), Why> {
        if !around.settled {
            return Err(Why::Early);
        }
        if let Some(why) = Self::must_end(around) {
            return Err(why);
        }
        self.on = true;
        self.dark = around.dark;
        self.fps = fps.clamp(1, FPS_MAX);
        self.link = around.link.unwrap_or(0);
        self.ends_ms = around.ms.wrapping_add(minutes.clamp(1, MINUTES_MAX) as u32 * 60_000);
        (self.heard_ms, self.told_ms) = (around.ms, around.ms);
        // What was under way is not finished: whoever watches begins afresh.
        (self.len, self.gone, self.want_key) = (0, 0, true);
        self.made_ms = around.ms.wrapping_sub(1_000);
        self.count = Count::default();
        Ok(())
    }

    pub fn stop(&mut self) {
        self.on = false;
        (self.len, self.gone) = (0, 0);
    }

    /// Lens said something.
    pub fn heard(&mut self, ms: u32) {
        self.heard_ms = ms;
    }

    /// Everything again, from the next frame on.
    pub fn key(&mut self) {
        self.want_key = true;
    }

    /// Looked at a few times a second while it is on: why it has ended just now, if it has; else
    /// whether the state is to be told.
    pub fn look(&mut self, around: &Around) -> Result<bool, Why> {
        let over = if let Some(why) = Self::must_end(around) {
            Some(why)
        } else if around.link != Some(self.link) {
            Some(Why::Link)
        } else if around.ms.wrapping_sub(self.ends_ms) as i32 >= 0 {
            Some(Why::Time)
        } else if around.ms.wrapping_sub(self.heard_ms) >= SILENT_MS {
            Some(Why::Silent)
        } else {
            None
        };
        if let Some(why) = over {
            self.stop();
            return Err(why);
        }
        let tell = around.dark != self.dark || around.ms.wrapping_sub(self.told_ms) >= TELL_EVERY_MS;
        if tell {
            (self.dark, self.told_ms) = (around.dark, around.ms);
        }
        Ok(tell)
    }

    /// The state for Lens; `why`: why it is off, or has been refused.
    pub fn state(&self, ms: u32, why: Option<Why>) -> [u8; 13] {
        let left = if self.on { self.ends_ms.wrapping_sub(ms).div_ceil(1_000).min(u16::MAX as u32) as u16 } else { 0 };
        let ([l0, l1], [w0, w1], [h0, h1]) = (left.to_le_bytes(), (WIDTH as u16).to_le_bytes(), (HEIGHT as u16).to_le_bytes());
        [HEAD[0], HEAD[1], STATE, self.on as u8, why.map_or(0, |why| why as u8), l0, l1, self.fps, self.dark as u8, w0, w1, h0, h1]
    }

    /// The display has shown another picture.
    pub fn drew(&mut self) {
        self.drawn = self.drawn.saturating_add(1);
    }

    fn sending(&self) -> bool {
        self.gone < self.len
    }

    /// How long until there may be a frame to make; 0: now.
    pub fn due_in_ms(&self, ms: u32) -> u32 {
        if self.sending() {
            // Looked at again soon.
            return 40;
        }
        let since = ms.wrapping_sub(self.made_ms);
        // The rest of a picture follows as soon as the link has taken the first part.
        let apart = if self.next_row > 0 { REST_AFTER_MS } else { 1_000 / self.fps.max(1) as u32 };
        let gap = apart.saturating_sub(since);
        if self.drawn > 0 || self.want_key || self.next_row > 0 {
            gap
        } else {
            KEY_EVERY_MS.saturating_sub(ms.wrapping_sub(self.key_ms)).max(gap)
        }
    }

    /// Make a frame of what the display shows, if one is due. `enough` is asked after each row
    /// that took work: true ends the frame there. True if there is now something to send.
    pub fn make(&mut self, buf: &mut Frame, ms: u32, picture: Picture<'_>, mut enough: impl FnMut() -> bool) -> bool {
        if !self.on || self.due_in_ms(ms) > 0 {
            return false;
        }
        self.passed = self.drawn.saturating_sub(1);
        self.count.passed = self.count.passed.saturating_add(self.passed as u16);
        (self.drawn, self.made_ms) = (0, ms);
        let key = self.want_key || (self.next_row == 0 && ms.wrapping_sub(self.key_ms) >= KEY_EVERY_MS);
        if key {
            (self.want_key, self.next_row, self.key_ms) = (false, 0, ms);
            self.rows = [0; HEIGHT];
        }
        let first = self.next_row as usize;
        self.next_row = 0;
        let mut out = Out { buf, len: 0 };
        out.repeat(first, 0x00, 128);
        let (mut same, mut like_above) = (0, 0);
        // The number of the row before, once there is one that whoever watches has.
        let mut before = 0;
        for y in first..HEIGHT {
            let row = picture.row(y);
            if row.len() != ROW {
                break;
            }
            let mark = number_of(row);
            let above = core::mem::replace(&mut before, mark);
            if self.rows[y] == mark {
                out.repeat(core::mem::take(&mut like_above), 0x80, 64);
                same += 1;
                continue;
            }
            // What was put off, a row at its longest and what may be put off after it.
            if out.len + ROW_MAX + 8 > FRAME_MAX || (out.len > 8 && enough()) {
                self.next_row = y as u8;
                break;
            }
            out.repeat(core::mem::take(&mut same), 0x00, 128);
            if above == mark {
                like_above += 1;
            } else {
                out.repeat(core::mem::take(&mut like_above), 0x80, 64);
                out.push(0xC0);
                code_row(row, (above != 0).then(|| picture.row(y - 1)), &mut out);
            }
            self.rows[y] = mark;
        }
        out.repeat(like_above, 0x80, 64);
        let len = out.len;
        let more = self.next_row > 0;
        if len <= first.div_ceil(128) && !more {
            // Drawn anew, and the same.
            return false;
        }
        self.flags = if key { WHOLE } else { 0 } | if more { MORE } else { 0 };
        (self.len, self.gone, self.piece) = (len as u16, 0, 0);
        self.number = self.number.wrapping_add(1);
        self.count.frames = self.count.frames.saturating_add(1);
        true
    }

    /// The next piece of the frame on its way, into `out`; its length, 0 if there is none. Call
    /// [`Self::sent`] once it has gone.
    pub fn piece(&self, buf: &Frame, out: &mut [u8]) -> usize {
        let (from, len) = (self.gone as usize, self.len as usize);
        if from >= len || out.len() <= PIECE_HEAD {
            return 0;
        }
        let size = (out.len() - PIECE_HEAD).min(len - from);
        let last = if from + size == len { LAST } else { 0 };
        let [n0, n1] = self.number.to_le_bytes();
        out[..PIECE_HEAD].copy_from_slice(&[HEAD[0], HEAD[1], FRAME, n0, n1, self.piece, self.flags | last, self.passed]);
        out[PIECE_HEAD..PIECE_HEAD + size].copy_from_slice(&buf[from..from + size]);
        PIECE_HEAD + size
    }

    /// The piece just asked for, `len` bytes, has gone.
    pub fn sent(&mut self, len: usize) {
        self.gone += len.saturating_sub(PIECE_HEAD) as u16;
        self.piece = self.piece.wrapping_add(1);
        self.count.bytes += len as u32;
    }
}

/// A row as a number, never 0. One changed word always changes it.
fn number_of(row: &[u8]) -> u32 {
    let mut number = 0x811C_9DC5u32;
    let mut add = |word: u32| number = (number ^ word).wrapping_mul(0x9E37_79B1).rotate_left(13);
    let (words, rest) = row.as_chunks::<4>();
    for word in words {
        add(u32::from_le_bytes(*word));
    }
    add(rest.iter().fold(0, |all, byte| all << 8 | *byte as u32));
    number.max(1)
}

struct Out<'a> {
    buf: &'a mut [u8; FRAME_MAX],
    len: usize,
}

impl Out<'_> {
    fn push(&mut self, byte: u8) {
        if let Some(at) = self.buf.get_mut(self.len) {
            *at = byte;
            self.len += 1;
        }
    }

    /// `count` rows under `code`, `most` to a byte.
    fn repeat(&mut self, mut count: usize, code: u8, most: usize) {
        while count > 0 {
            let now = count.min(most);
            self.push(code | (now - 1) as u8);
            count -= now;
        }
    }

    /// A run of `count` pixels: up to `most` in the byte itself, more in one after it.
    fn run(&mut self, code: u8, count: usize, most: usize) {
        if count <= most {
            self.push(code | (count - 1) as u8);
        } else {
            self.push(code | most as u8);
            self.push((count - most - 1) as u8);
        }
    }
}

fn pixel(row: &[u8], x: usize) -> u8 {
    let both = row[x / 2];
    if x % 2 == 0 { both >> 4 } else { both & 15 }
}

/// The four pixels from `x` on, which must be there.
fn four(row: &[u8], x: usize) -> u32 {
    let at = x / 2;
    let two = (row[at] as u32) << 8 | row[at + 1] as u32;
    if x % 2 == 0 { two } else { (two << 4 | (row[at + 2] >> 4) as u32) & 0xFFFF }
}

/// How many pixels from `x` on, up to the row's end, are as in `above`, or without one of the
/// level that fills `fill`.
fn alike(row: &[u8], x: usize, above: Option<&[u8]>, fill: u32) -> usize {
    let word = |of: &[u8], at: usize| of.get(at..).and_then(|rest| rest.first_chunk::<4>()).map(|four| u32::from_le_bytes(*four));
    let mut at = x / 2;
    // The first byte counts from its right half if that is where `x` is.
    let mut mask = if x % 2 == 1 { 0xFFFF_FF0F } else { u32::MAX };
    while let Some(here) = word(row, at) {
        let differs = (here ^ above.map_or(Some(fill), |above| word(above, at)).unwrap_or(0)) & mask;
        if differs != 0 {
            let bytes = differs.trailing_zeros() as usize / 8;
            let left_alike = (differs >> (bytes * 8)) & 0xF0 == 0;
            return (at + bytes) * 2 + left_alike as usize - x;
        }
        (at, mask) = (at + 4, u32::MAX);
    }
    // What is left is less than a word.
    let mut x_now = x.max(at * 2);
    while x_now < row.len() * 2 && pixel(row, x_now) == above.map_or(fill as u8 & 15, |above| pixel(above, x_now)) {
        x_now += 1;
    }
    x_now - x
}

/// Shorter runs cost as much as the pixels themselves.
const RUN_LEAST: usize = 4;
const LEVEL_RUN_LEAST: usize = 6;

fn code_row(row: &[u8], above: Option<&[u8]>, out: &mut Out<'_>) {
    let (mut x, mut plain_from) = (0, 0);
    // The four pixels from `x` on, and those above them.
    let at_x = |x: usize| (four(row, x), above.map_or(0, |above| four(above, x)));
    let (mut here, mut over) = at_x(0);
    loop {
        let level = (here >> 12) as u8;
        let same = if here == level as u32 * 0x1111 { alike(row, x, None, level as u32 * 0x1111_1111) } else { 0 };
        let copied = match above {
            Some(_) if x + same < WIDTH && over == here => alike(row, x, above, 0),
            _ => 0,
        };
        let (code, count, most) = if copied > same {
            (0x40, copied.min(319), 63)
        } else if level == 0 && same > 0 {
            (0x00, same.min(319), 63)
        } else if same >= LEVEL_RUN_LEAST {
            (0x80 | level << 2, same.min(259), 3)
        } else if copied > 0 {
            (0x40, copied, 63)
        } else if x + RUN_LEAST < WIDTH {
            // One further on.
            here = (here << 4 | pixel(row, x + RUN_LEAST) as u32) & 0xFFFF;
            over = (over << 4 | above.map_or(0, |above| pixel(above, x + RUN_LEAST)) as u32) & 0xFFFF;
            x += 1;
            continue;
        } else {
            break;
        };
        plain(row, plain_from, x, out);
        out.run(code, count, most);
        x += count;
        plain_from = x;
        if x + RUN_LEAST > WIDTH {
            break;
        }
        (here, over) = at_x(x);
    }
    plain(row, plain_from, WIDTH, out);
}

/// The pixels `from..to` one by one.
fn plain(row: &[u8], mut from: usize, to: usize, out: &mut Out<'_>) {
    if to - from <= 2 {
        for x in from..to {
            out.push(0x80 | pixel(row, x) << 2);
        }
        return;
    }
    while from < to {
        let count = (to - from).min(64);
        out.push(0xC0 | (count - 1) as u8);
        for at in from / 2..from / 2 + count.div_ceil(2) {
            // An odd number leaves half a byte over, which means nothing.
            let next = row.get(at + 1).map_or(0, |next| next >> 4);
            out.push(if from % 2 == 0 { row[at] } else { row[at] << 4 | next });
        }
        from += count;
    }
}

/// What Lens and the desktop's page do with the pieces, written down here for the tests. Nothing
/// on the glasses uses it.
pub struct Viewer {
    /// Two pixels to a byte.
    pub rows: [[u8; ROW]; HEIGHT],
    /// Rows received since the last beginning.
    pub have: [bool; HEIGHT],
    /// The number of the frame before; `None` until one with [`WHOLE`] has come.
    pub number: Option<u16>,
    pub flags: u8,
    pub passed: u32,
    buf: [u8; FRAME_MAX],
    len: usize,
    pieces: u8,
}

/// What a piece led to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Not the last of its frame.
    Part,
    Frame,
    /// Something is missing: ask for [`KEY`], and pass over everything until it comes.
    Lost,
}

impl Default for Viewer {
    fn default() -> Self {
        Self::new()
    }
}

impl Viewer {
    pub const fn new() -> Self {
        Self { rows: [[0; ROW]; HEIGHT], have: [false; HEIGHT], number: None, flags: 0, passed: 0, buf: [0; FRAME_MAX], len: 0, pieces: 0 }
    }

    pub fn take(&mut self, message: &[u8]) -> Option<Seen> {
        let [FRAME, n0, n1, piece, flags, passed, data @ ..] = message.strip_prefix(&HEAD)? else { return None };
        if *piece == 0 {
            (self.len, self.pieces) = (0, 0);
        }
        let end = self.len + data.len();
        if *piece != self.pieces || end > FRAME_MAX {
            self.number = None;
            return Some(Seen::Lost);
        }
        self.buf[self.len..end].copy_from_slice(data);
        (self.len, self.pieces) = (end, self.pieces.wrapping_add(1));
        if flags & LAST == 0 {
            return Some(Seen::Part);
        }
        let number = u16::from_le_bytes([*n0, *n1]);
        if flags & WHOLE != 0 {
            self.have = [false; HEIGHT];
        } else if self.number.is_none_or(|before| before.wrapping_add(1) != number) {
            self.number = None;
            return Some(Seen::Lost);
        }
        (self.number, self.flags) = (Some(number), *flags);
        self.passed += *passed as u32;
        if self.apply().is_none() {
            self.number = None;
            return Some(Seen::Lost);
        }
        Some(Seen::Frame)
    }

    /// `None` if the frame is not one.
    fn apply(&mut self) -> Option<()> {
        let mut bytes = self.buf[..self.len].iter().copied();
        let mut y = 0;
        while let Some(code) = bytes.next() {
            match code {
                0..=0x7F => y += code as usize + 1,
                0x80..=0xBF => {
                    for _ in 0..=code & 63 {
                        let above = *self.rows.get(y.checked_sub(1)?)?;
                        *self.rows.get_mut(y)? = above;
                        self.have[y] = true;
                        y += 1;
                    }
                }
                0xC0 => {
                    let above = if y > 0 { *self.rows.get(y - 1)? } else { [0; ROW] };
                    let mut row = [0u8; ROW];
                    let mut x = 0;
                    let mut put = |x: &mut usize, level: u8| {
                        *row.get_mut(*x / 2)? |= if *x % 2 == 0 { level << 4 } else { level };
                        *x += 1;
                        Some(())
                    };
                    while x < WIDTH {
                        let code = bytes.next()?;
                        let count = match (code >> 6, code & 63) {
                            (2, low) if low & 3 == 3 => 4 + bytes.next()? as usize,
                            (2, low) => (low & 3) as usize + 1,
                            (0 | 1, 63) => 64 + bytes.next()? as usize,
                            (_, low) => low as usize + 1,
                        };
                        let mut both = 0;
                        for at in 0..count {
                            let level = match code >> 6 {
                                0 => 0,
                                1 => pixel(above.get(x / 2).map(|_| &above[..])?, x),
                                2 => code >> 2 & 15,
                                _ if at % 2 == 0 => {
                                    both = bytes.next()?;
                                    both >> 4
                                }
                                _ => both & 15,
                            };
                            put(&mut x, level)?;
                        }
                    }
                    *self.rows.get_mut(y)? = row;
                    self.have[y] = true;
                    y += 1;
                }
                _ => return None,
            }
        }
        (y <= HEIGHT).then_some(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    fn around(ms: u32) -> Around {
        Around { ms, settled: true, link: Some(7), update: false, folded: false, battery: Some(80), heat: false, dark: false }
    }

    /// A mirror and its room, with the remains of something else in it as on the glasses.
    struct Kept {
        mirror: Mirror,
        frame: Frame,
    }

    impl core::ops::Deref for Kept {
        type Target = Mirror;
        fn deref(&self) -> &Mirror {
            &self.mirror
        }
    }

    impl core::ops::DerefMut for Kept {
        fn deref_mut(&mut self) -> &mut Mirror {
            &mut self.mirror
        }
    }

    impl Kept {
        fn new() -> Box<Self> {
            Box::new(Self { mirror: Mirror::new(), frame: [0xA5; FRAME_MAX] })
        }

        fn make(&mut self, ms: u32, picture: Picture<'_>, enough: impl FnMut() -> bool) -> bool {
            self.mirror.make(&mut self.frame, ms, picture, enough)
        }

        fn piece(&self, out: &mut [u8]) -> usize {
            self.mirror.piece(&self.frame, out)
        }
    }

    fn on(fps: u8) -> Box<Kept> {
        let mut mirror = Kept::new();
        mirror.start(2, fps, &around(100_000)).unwrap();
        mirror
    }

    fn picture(bytes: &[u8]) -> Picture<'_> {
        Picture { bytes, first: 0, stride: ROW, down: 0 }
    }

    /// All pieces of the frame on its way, as `size` a piece at most.
    fn pieces(mirror: &mut Kept, size: usize) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        loop {
            let mut out = vec![0u8; size];
            let len = mirror.piece(&mut out);
            if len == 0 {
                return all;
            }
            mirror.sent(len);
            out.truncate(len);
            all.push(out);
        }
    }

    fn show(mirror: &mut Kept, viewer: &mut Viewer, size: usize) -> Option<Seen> {
        pieces(mirror, size).iter().filter_map(|piece| viewer.take(piece)).last()
    }

    fn noise(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    fn seen_rows(viewer: &Viewer) -> Vec<u8> {
        viewer.rows.iter().flatten().copied().collect()
    }

    /// The phone sees the picture as it was drawn, not as it was moved for one eye.
    #[test]
    fn a_picture_moved_for_an_eye_is_shown_as_it_was_drawn() {
        let mut seed = 0x77;
        let drawn: Vec<u8> = (0..ROW * HEIGHT).map(|_| noise(&mut seed) as u8 & 0x11).collect();
        for down in [-8i8, -1, 0, 5] {
            let moved: Vec<u8> = (0..HEIGHT as isize)
                .flat_map(|y| {
                    let from = usize::try_from(y - down as isize).ok().filter(|from| *from < HEIGHT);
                    from.map_or(vec![0xEE; ROW], |from| drawn[from * ROW..][..ROW].to_vec())
                })
                .collect();
            let (mut mirror, mut viewer) = (on(10), Box::new(Viewer::new()));
            let mut ms = 100_000;
            loop {
                ms += 100;
                assert!(mirror.make(ms, Picture { down, ..picture(&moved) }, || false));
                assert_eq!(show(&mut mirror, &mut viewer, 234), Some(Seen::Frame));
                if mirror.next_row == 0 {
                    break;
                }
            }
            for (y, row) in seen_rows(&viewer).chunks(ROW).enumerate() {
                // The rows that were moved off the display are black.
                let there = (0..HEIGHT as isize).contains(&(y as isize + down as isize));
                let want = if there { &drawn[y * ROW..][..ROW] } else { &[0; ROW][..] };
                assert_eq!(row, want, "{down}: row {y}");
            }
        }
    }

    #[test]
    fn any_picture_arrives_as_it_was_however_it_changes_and_no_row_is_longer_than_said() {
        let mut seed = 0x1234_5678;
        for kind in 0..6u32 {
            let mut mirror = on(10);
            let mut viewer = Box::new(Viewer::new());
            let mut bytes = vec![0u8; ROW * HEIGHT];
            let mut ms = 100_000;
            for step in 0..40 {
                // Noise, noise in few levels, short runs, long runs, copies of the row above
                // with faults, and small changes.
                match kind {
                    0 => bytes.iter_mut().for_each(|b| *b = noise(&mut seed) as u8),
                    1 => bytes.iter_mut().for_each(|b| *b = noise(&mut seed) as u8 & 0x11),
                    2 | 3 => {
                        let (mut x, most) = (0, if kind == 2 { 9 } else { 700 });
                        while x < WIDTH * HEIGHT {
                            let (level, run) = (noise(&mut seed) as u8 & 15, 1 + noise(&mut seed) as usize % most);
                            for at in x..(x + run).min(WIDTH * HEIGHT) {
                                let b = &mut bytes[at / 2];
                                *b = if at % 2 == 0 { *b & 15 | level << 4 } else { *b & 0xF0 | level };
                            }
                            x += run;
                        }
                    }
                    4 => {
                        for at in ROW..bytes.len() {
                            bytes[at] = if noise(&mut seed) % 5 == 0 { noise(&mut seed) as u8 } else { bytes[at - ROW] };
                        }
                    }
                    _ => {
                        let at = noise(&mut seed) as usize % bytes.len();
                        bytes[at] ^= 1 + (noise(&mut seed) as u8 & 0x70);
                        if step % 7 == 0 {
                            bytes.copy_within(0..100 * ROW, 50 * ROW);
                        }
                    }
                }
                mirror.drew();
                // As many frames as it takes.
                loop {
                    ms += 100;
                    if mirror.make(ms, picture(&bytes), || false) {
                        assert!(mirror.len as usize <= FRAME_MAX);
                        assert_eq!(show(&mut mirror, &mut viewer, 234), Some(Seen::Frame), "{kind} {step}");
                    }
                    if mirror.next_row == 0 {
                        break;
                    }
                }
                assert!(seen_rows(&viewer) == bytes, "{kind} {step}");
                assert!(viewer.have.iter().all(|have| *have));
            }
        }
    }

    #[test]
    fn the_worst_rows_are_shorter_than_the_room_kept_for_one() {
        let mut worst = 0;
        // Every rhythm of plain pixels and runs, the runs of black, of a level and of the row above.
        for plain_px in 1..12usize {
            for run in 3..9usize {
                for what in 0..3 {
                    let mut above = [0u8; ROW];
                    let mut row = [0u8; ROW];
                    let set = |row: &mut [u8; ROW], x: usize, v: u8| row[x / 2] |= if x % 2 == 0 { v << 4 } else { v };
                    for x in 0..WIDTH {
                        let at = x % (plain_px + run);
                        let level = if at < plain_px || what == 2 { 1 + (x % 14) as u8 } else if what == 0 { 0 } else { 9 };
                        set(&mut row, x, level);
                        set(&mut above, x, if at < plain_px { 15 } else if what == 2 { level } else { 3 });
                    }
                    let mut buf = [0u8; FRAME_MAX];
                    let mut out = Out { buf: &mut buf, len: 0 };
                    code_row(&row, Some(&above), &mut out);
                    worst = worst.max(out.len);
                }
            }
        }
        assert!(worst + 1 < ROW_MAX, "{worst}");
    }

    #[test]
    fn a_frame_ends_when_told_and_the_next_goes_on_from_there() {
        let mut seed = 99;
        let mut bytes: Vec<u8> = (0..ROW * HEIGHT).map(|_| noise(&mut seed) as u8).collect();
        let mut mirror = on(10);
        let mut viewer = Box::new(Viewer::new());
        mirror.drew();
        let mut rows = 0;
        assert!(mirror.make(100_000, picture(&bytes), || {
            rows += 1;
            rows == 5
        }));
        assert_eq!((mirror.flags, mirror.next_row), (WHOLE | MORE, 6 - 1));
        show(&mut mirror, &mut viewer, 234);
        // The picture changes above and below before the rest is made: in the end it is right.
        bytes[3] ^= 0x31;
        bytes[4 * ROW + 9] ^= 0x31;
        bytes[100 * ROW] ^= 0x31;
        mirror.drew();
        let mut ms = 100_000;
        for _ in 0..200 {
            ms += 100;
            if mirror.make(ms, picture(&bytes), || false) {
                show(&mut mirror, &mut viewer, 60);
            }
        }
        assert!(seen_rows(&viewer) == bytes);
    }

    #[test]
    fn frames_are_made_only_when_due_and_what_was_passed_over_is_counted() {
        let mut bytes = vec![0u8; ROW * HEIGHT];
        let mut mirror = on(5);
        let mut viewer = Box::new(Viewer::new());
        assert!(mirror.make(100_000, picture(&bytes), || false));
        // While it is on its way there is no other, whatever is drawn.
        let first = mirror.piece(&mut [0u8; 12]);
        bytes[500] = 0x80;
        (0..6).for_each(|_| mirror.drew());
        assert!(!mirror.make(101_000, picture(&bytes), || false));
        assert!(first > 0);
        assert_eq!(show(&mut mirror, &mut viewer, 234), Some(Seen::Frame));
        assert!(mirror.make(101_000, picture(&bytes), || false));
        assert_eq!(show(&mut mirror, &mut viewer, 234), Some(Seen::Frame));
        assert_eq!((viewer.passed, mirror.count.passed, mirror.count.frames), (5, 5, 2));
        // Not before its time; and a picture drawn anew that is the same is no frame.
        bytes[501] = 0x80;
        mirror.drew();
        assert!(!mirror.make(101_100, picture(&bytes), || false));
        assert_eq!(mirror.due_in_ms(101_100), 100);
        assert!(mirror.make(101_200, picture(&bytes), || false));
        show(&mut mirror, &mut viewer, 234);
        mirror.drew();
        assert!(!mirror.make(101_400, picture(&bytes), || false));
        // Nothing drawn: nothing until all rows are due again.
        assert_eq!(mirror.due_in_ms(101_600), 3_400);
        assert!(mirror.make(105_000, picture(&bytes), || false));
        assert_eq!(mirror.flags, WHOLE);
        assert!(show(&mut mirror, &mut viewer, 234) == Some(Seen::Frame) && seen_rows(&viewer) == bytes);
    }

    #[test]
    fn a_lost_frame_is_noticed_and_all_rows_mend_it() {
        let mut bytes = vec![0u8; ROW * HEIGHT];
        let mut mirror = on(10);
        let mut viewer = Box::new(Viewer::new());
        let mut ms = 100_000;
        for (n, lose) in [false, false, true, false, false, false].into_iter().enumerate() {
            bytes[(n + 1) * 700] = 0x5A;
            mirror.drew();
            if n == 4 {
                mirror.key();
            }
            assert!(mirror.make(ms, picture(&bytes), || false));
            let all = pieces(&mut mirror, 12);
            assert!(all.len() > 1);
            let seen = all.iter().skip(lose as usize).filter_map(|piece| viewer.take(piece)).last();
            // Without its first piece a frame is lost, and so is every one until a whole one.
            assert_eq!(seen, Some(if n == 2 || n == 3 { Seen::Lost } else { Seen::Frame }), "{n}");
            ms += 100;
        }
        assert!(seen_rows(&viewer) == bytes);
        // Someone who comes later sees nothing before a whole one.
        let mut late = Box::new(Viewer::new());
        bytes[9] = 1;
        mirror.drew();
        assert!(mirror.make(ms, picture(&bytes), || false));
        assert_eq!(show(&mut mirror, &mut late, 234), Some(Seen::Lost));
    }

    #[test]
    fn it_ends_by_itself_for_every_reason_and_says_which() {
        type Change = fn(&mut Around);
        let cases: [(Why, u32, Change); 9] = [
            (Why::Time, 120_000, |_| {}),
            (Why::Silent, SILENT_MS, |_| {}),
            (Why::Link, 100, |a| a.link = None),
            (Why::Link, 100, |a| a.link = Some(8)),
            (Why::Folded, 100, |a| a.folded = true),
            (Why::Battery, 100, |a| a.battery = Some(14)),
            (Why::Battery, 100, |a| a.battery = None),
            (Why::Heat, 100, |a| a.heat = true),
            (Why::Update, 100, |a| (a.update, a.link) = (true, None)),
        ];
        for (why, after, change) in cases {
            let mut mirror = on(5);
            mirror.make(100_000, picture(&vec![9u8; ROW * HEIGHT]), || false);
            if why == Why::Time {
                mirror.heard(100_000 + after - 1);
            }
            let mut now = around(100_000 + after - 1);
            assert!(mirror.look(&now).is_ok(), "{why:?}");
            now.ms += 1;
            change(&mut now);
            assert_eq!(mirror.look(&now), Err(why));
            // Off: nothing is sent, nothing is made, and it says why.
            assert!(!mirror.is_on() && mirror.piece(&mut [0; 99]) == 0);
            mirror.drew();
            assert!(!mirror.make(now.ms + 9_000, picture(&vec![1u8; ROW * HEIGHT]), || false));
            assert_eq!(mirror.state(now.ms, Some(why))[2..7], [STATE, 0, why as u8, 0, 0]);
        }
    }

    #[test]
    fn it_does_not_begin_where_it_would_have_to_end_nor_soon_after_a_start() {
        let mut mirror = Kept::new();
        let refused = |mirror: &mut Kept, change: fn(&mut Around)| {
            let mut now = around(5);
            change(&mut now);
            let said = mirror.start(5, 5, &now);
            assert!(said.is_ok() == mirror.is_on());
            said
        };
        assert_eq!(refused(&mut mirror, |a| a.settled = false), Err(Why::Early));
        assert_eq!(refused(&mut mirror, |a| a.folded = true), Err(Why::Folded));
        assert_eq!(refused(&mut mirror, |a| a.battery = Some(3)), Err(Why::Battery));
        assert_eq!(refused(&mut mirror, |a| a.heat = true), Err(Why::Heat));
        assert_eq!(refused(&mut mirror, |a| a.link = None), Err(Why::Link));
        assert_eq!(refused(&mut mirror, |a| a.battery = Some(15)), Ok(()));
    }

    #[test]
    fn the_state_is_told_now_and_then_and_when_the_display_goes_off() {
        let mut mirror = on(5);
        assert_eq!(mirror.look(&around(100_300)), Ok(false));
        let dark = Around { dark: true, ..around(100_400) };
        assert_eq!(mirror.look(&dark), Ok(true));
        assert_eq!(mirror.look(&dark), Ok(false));
        assert_eq!(mirror.look(&Around { ms: 105_400, ..dark }), Ok(true));
        // `ios/Lens/Link/MirrorWire.swift` reads these bytes.
        assert_eq!(mirror.state(100_400, None), [1, 6, 0x81, 1, 0, 120, 0, 5, 1, 0x1C, 2, 220, 0]);
    }

    #[test]
    fn what_lens_asks_is_read_and_what_is_not_known_is_passed_over() {
        assert_eq!(Ask::read(&[1, 6, 1, 5, 4]), Some(Ask::Start { minutes: 5, fps: 4 }));
        assert_eq!(Ask::read(&[1, 6, 1, 200, 0, 77]), Some(Ask::Start { minutes: MINUTES_MAX, fps: 1 }));
        assert_eq!([2, 3, 4].map(|op| Ask::read(&[1, 6, op, 9])), [Some(Ask::Stop), Some(Ask::Key), Some(Ask::Here)]);
        for other in [&[1u8, 6][..], &[1, 6, 1, 5], &[1, 6, 9], &[2, 6, 2], &[1, 5, 2], &[]] {
            assert_eq!(Ask::read(other), None);
        }
        // Glasses that do not know the mirror take its messages for nothing at all.
        assert!(crate::AppPayload::decode(&[1, 6, 1, 5, 5]).is_err());
    }

    #[test]
    fn the_sound_goes_first_and_a_slow_link_means_fewer_frames_not_a_queue() {
        // The link's queue of eight and a slow link: `taken` pieces of 234 bytes every 15 ms.
        // The sound: a block of nine pieces every 240 ms. The mirror: a new picture every 50 ms.
        let run = |taken: usize, mirror_on: bool| {
            let mut mirror = on(10);
            let mut seed = 5;
            let (mut queue, mut owed, mut since) = (std::collections::VecDeque::new(), 0, 0);
            let (mut longest, mut frames, mut oldest) = (0, 0, 0);
            let mut made_at = 0;
            for ms in 0..60_000u32 {
                if ms % 240 == 0 {
                    (owed, since) = (owed + 9, if owed == 0 { ms } else { since });
                }
                while owed > 0 && queue.len() < 8 {
                    owed -= 1;
                    queue.push_back((true, since, owed == 0));
                }
                if mirror_on && ms % 50 == 0 {
                    let bytes: Vec<u8> = (0..ROW * HEIGHT).map(|at| if at / ROW % 6 == 0 { noise(&mut seed) as u8 } else { 0 }).collect();
                    mirror.drew();
                    if mirror.make(100_000 + ms, picture(&bytes), || false) {
                        (frames, made_at) = (frames + 1, ms);
                    }
                }
                if ms % 5 == 0 {
                    let mut out = [0u8; 234];
                    while may_send(8 - queue.len(), owed > 0) {
                        let len = mirror.piece(&mut out);
                        if len == 0 {
                            break;
                        }
                        mirror.sent(len);
                        queue.push_back((false, made_at, out[6] & LAST != 0));
                    }
                }
                if ms % 15 == 0 {
                    for (sound, from, last) in (0..taken).filter_map(|_| queue.pop_front()) {
                        match (sound, last) {
                            (true, true) => longest = longest.max(ms - from),
                            (false, true) => oldest = oldest.max(ms - from),
                            _ => {}
                        }
                    }
                }
            }
            (longest, frames, oldest, mirror.count.passed)
        };
        for taken in [1, 2, 4] {
            let (alone, ..) = run(taken, false);
            let (with, frames, oldest, passed) = run(taken, true);
            // The sound waits for the four pieces before it at most.
            assert!(with <= alone + 15 * 4 / taken as u32 + 15, "{taken}: {alone} {with}");
            // A frame is never older than its own sending takes, sound in between counted.
            assert!(frames > 20 && oldest < 6_000 / taken as u32, "{taken}: {frames} {oldest}");
            assert!(passed > 0);
        }
    }

    #[test]
    fn off_it_does_nothing_at_all() {
        let mut mirror = Kept::new();
        let nothing = || panic!("not asked");
        // Not even the picture is looked at: there is none.
        for ms in [0, 1, 1_000, 100_000] {
            assert!(!mirror.make(ms, picture(&[]), nothing));
            assert_eq!(mirror.piece(&mut [0; 234]), 0);
        }
        assert_eq!((mirror.rows, mirror.count, mirror.number), ([0; HEIGHT], Count::default(), 0));
    }

    #[test]
    fn made_up_pieces_never_break_the_viewer() {
        let mut seed = 77;
        let mut viewer = Box::new(Viewer::new());
        for _ in 0..3_000 {
            let mut piece = vec![1u8, 6, FRAME, 1, 0, 0, LAST | WHOLE, 0];
            piece.extend((0..noise(&mut seed) % 400).map(|_| noise(&mut seed) as u8 | if noise(&mut seed) % 3 == 0 { 0xC0 } else { 0 }));
            let _ = viewer.take(&piece);
        }
    }
}
