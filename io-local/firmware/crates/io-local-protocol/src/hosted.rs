//! Hosted apps (`0xF1`, app tag `0x04`): the app runs on the phone, the glasses only draw what
//! it asks for and say what the wearer did.
//!
//! **Screens.** The phone sends a whole screen as one *display list*: a run of small drawing
//! commands ([`Op`]) of at most [`MAX_FRAME_BYTES`]. It is cut into [`HostedMessage::FramePart`]s
//! that each fit one link payload, and is shown only once every part has come and the whole list
//! has passed [`check_frame`]; so a screen is never half drawn. Each has a revision.
//!
//! **Sessions.** The glasses give every opening of an app a new session number. Anything for
//! another session (an app that has since been closed) is ignored.
//!
//! **Pace.** [`HostedReply::Status`] says which revision is on the display and how long to wait
//! before the next. The phone sends one screen at a time and waits for that answer.
//!
//! **Motion.** With [`HostedMessage::Motion`] an app that the wearer allowed it asks to be told of
//! nods or of glances up. Nothing of the kind is sent unasked, and no longer than the app is open.
//! [`HostedReply::Motion`] says what it is now told of; glasses that do not answer cannot do it.
//! It can ask for the motion sensor's raw samples too: `hosted_motion`.
//!
//! Positions are pixels of the 540 x 220 picture; the wire is little-endian.

use heapless::{String, Vec};

use crate::wire::{ProtoError, Reader, Writer};
use crate::{APP_TAG_HOSTED, PROTOCOL_VERSION};

/// The most bytes one screen may be.
pub const MAX_FRAME_BYTES: usize = 2048;
/// The most of a screen one part carries.
pub const FRAME_PART_BYTES: usize = 440;
/// The most apps the phone may offer, and the longest name of one in UTF-8 bytes.
pub const MAX_APPS: usize = 8;
pub const MAX_APP_NAME_BYTES: usize = 24;

/// First byte of a display list.
pub const FRAME_VERSION: u8 = 1;
/// The most commands in one screen.
pub const MAX_OPS: usize = 96;
/// The most a screen may cost to draw ([`cost`]). One unit is about ten words of the GPU's
/// command buffer, which holds 12,288 for one eye's picture: this leaves a quarter of it for
/// what the glasses draw over an app. (Measured on the desktop with every icon and numeral.)
pub const MAX_COST: usize = 900;
/// The longest single text in UTF-8 bytes, and the longest run of numerals.
pub const MAX_TEXT_BYTES: usize = 160;
pub const MAX_NUMERALS: usize = 12;
/// The largest picture either way.
pub const MAX_BITMAP_SIDE: u8 = 64;
/// How far off the picture a position may be.
pub const MAX_COORD: i16 = 1024;

pub const MSG_CATALOG: u8 = 0x01;
pub const MSG_FRAME_PART: u8 = 0x02;
pub const MSG_KEEPALIVE: u8 = 0x03;
pub const MSG_CLOSE: u8 = 0x04;
pub const MSG_MOTION: u8 = 0x05;
pub const MSG_OPEN: u8 = 0x11;
pub const MSG_INPUT: u8 = 0x12;
pub const MSG_STATUS: u8 = 0x13;
pub const MSG_MOTION_NOW: u8 = 0x14;

/// What of the head's movements an app asks to be told of, as bits.
pub const NODS: u8 = 1;
pub const GLANCES_UP: u8 = 2;

/// One app the phone offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostedApp {
    /// The phone's number for it.
    pub id: u16,
    /// Icon id as in [`Op::Icon`].
    pub icon: u8,
    pub name: String<MAX_APP_NAME_BYTES>,
}

/// Phone to glasses.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // no allocator here
pub enum HostedMessage {
    /// The apps on offer, all of them: takes the place of the list before.
    Catalog(Vec<HostedApp, MAX_APPS>),
    FramePart {
        session: u8,
        rev: u16,
        index: u8,
        count: u8,
        /// Length of the whole display list.
        total: u16,
        data: Vec<u8, FRAME_PART_BYTES>,
    },
    /// The app is still there, though it has nothing new to show: the answer to
    /// [`StatusNote::Asking`].
    Keepalive { session: u8 },
    /// The app has ended.
    Close { session: u8 },
    /// Which movements of the head to tell the app of: [`NODS`], [`GLANCES_UP`], both or none; and
    /// how many raw samples a second to send it.
    Motion { session: u8, events: u8, rate: u8 },
}

/// What the wearer did, for the app. Only these exist: what belongs to the glasses themselves
/// (double press, long press, shake) has no form here at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostedInput {
    /// The crown turned this many steps, below zero for up.
    Turn(i8),
    /// The crown pressed once, or the temple tapped.
    Press,
    /// Only for an app that asked ([`HostedMessage::Motion`]).
    Nod,
    GlanceUp,
}

/// Glasses to phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostedReply {
    /// The wearer chose app `id`; this opening of it is `session`.
    Open { id: u16, session: u8 },
    Input { session: u8, input: HostedInput },
    Status {
        session: u8,
        /// The revision on the display; 0 before the first.
        shown: u16,
        /// The least time from one screen to the next, in milliseconds.
        gap_ms: u16,
        /// What became of the last thing sent.
        note: StatusNote,
    },
    /// What the app is told of from now on: the answer to [`HostedMessage::Motion`].
    /// A `rate` of 0 where one was asked for: these glasses do not send that.
    Motion { session: u8, events: u8, rate: u8 },
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusNote {
    Fine = 0,
    /// A part was lost: send the newest screen again.
    Resend = 1,
    /// The screen broke a rule and was not shown. Sending it again will not help.
    Refused = 2,
    /// Nothing has come for a while: is the app still there? The phone answers with a screen or
    /// a [`HostedMessage::Keepalive`]. Asked from here because a phone lets Lens sleep in the
    /// background, and a message from the glasses is what wakes it.
    Asking = 3,
}

impl HostedMessage {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, ProtoError> {
        let mut w = Writer::new(out);
        w.write_u8(PROTOCOL_VERSION)?;
        w.write_u8(APP_TAG_HOSTED)?;
        self.encode_body(&mut w)?;
        Ok(w.pos())
    }

    pub(crate) fn encode_body(&self, w: &mut Writer<'_>) -> Result<(), ProtoError> {
        match self {
            Self::Catalog(apps) => {
                w.write_u8(MSG_CATALOG)?;
                w.write_u8(apps.len() as u8)?;
                for app in apps {
                    w.write_u16(app.id)?;
                    w.write_u8(app.icon)?;
                    w.write_u8(app.name.len() as u8)?;
                    w.write_raw(app.name.as_bytes())?;
                }
            }
            Self::FramePart { session, rev, index, count, total, data } => {
                w.write_u8(MSG_FRAME_PART)?;
                w.write_u8(*session)?;
                w.write_u16(*rev)?;
                w.write_u8(*index)?;
                w.write_u8(*count)?;
                w.write_u16(*total)?;
                w.write_raw(data)?;
            }
            Self::Keepalive { session } => {
                w.write_u8(MSG_KEEPALIVE)?;
                w.write_u8(*session)?;
            }
            Self::Close { session } => {
                w.write_u8(MSG_CLOSE)?;
                w.write_u8(*session)?;
            }
            Self::Motion { session, events, rate } => {
                w.write_u8(MSG_MOTION)?;
                w.write_u8(*session)?;
                w.write_u8(*events)?;
                w.write_u8(*rate)?;
            }
        }
        Ok(())
    }

    pub(crate) fn decode_body(r: &mut Reader<'_>) -> Result<Self, ProtoError> {
        let message = match r.read_u8()? {
            MSG_CATALOG => {
                let count = r.read_u8()?;
                let mut apps = Vec::new();
                for _ in 0..count {
                    let id = r.read_u16()?;
                    let icon = r.read_u8()?;
                    let len = r.read_u8()? as usize;
                    let text = core::str::from_utf8(r.read_exact(len)?).map_err(|_| ProtoError::InvalidUtf8)?;
                    let mut name = String::new();
                    name.push_str(text).map_err(|_| ProtoError::BufferTooSmall)?;
                    apps.push(HostedApp { id, icon, name }).map_err(|_| ProtoError::BufferTooSmall)?;
                }
                Self::Catalog(apps)
            }
            MSG_FRAME_PART => {
                let (session, rev) = (r.read_u8()?, r.read_u16()?);
                let (index, count, total) = (r.read_u8()?, r.read_u8()?, r.read_u16()?);
                let len = r.remaining();
                let size = total as usize;
                // Every part but the last is full, so where each belongs follows from its number.
                let fits = size > 0
                    && size <= MAX_FRAME_BYTES
                    && index < count
                    && count as usize == size.div_ceil(FRAME_PART_BYTES)
                    && len == (size - index as usize * FRAME_PART_BYTES).min(FRAME_PART_BYTES);
                if !fits {
                    return Err(ProtoError::InvalidTag);
                }
                let mut data = Vec::new();
                data.extend_from_slice(r.read_exact(len)?).map_err(|_| ProtoError::BufferTooSmall)?;
                Self::FramePart { session, rev, index, count, total, data }
            }
            MSG_KEEPALIVE => Self::Keepalive { session: r.read_u8()? },
            MSG_CLOSE => Self::Close { session: r.read_u8()? },
            MSG_MOTION => Self::Motion { session: r.read_u8()?, events: r.read_u8()?, rate: r.read_u8()? },
            _ => return Err(ProtoError::InvalidTag),
        };
        if r.is_empty() { Ok(message) } else { Err(ProtoError::InvalidTag) }
    }
}

impl HostedReply {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, ProtoError> {
        let mut w = Writer::new(out);
        w.write_u8(PROTOCOL_VERSION)?;
        w.write_u8(APP_TAG_HOSTED)?;
        match *self {
            Self::Open { id, session } => {
                w.write_u8(MSG_OPEN)?;
                w.write_u16(id)?;
                w.write_u8(session)?;
            }
            Self::Input { session, input } => {
                w.write_u8(MSG_INPUT)?;
                w.write_u8(session)?;
                let (kind, steps) = match input {
                    HostedInput::Turn(steps) => (1, steps),
                    HostedInput::Press => (2, 0),
                    HostedInput::Nod => (3, 0),
                    HostedInput::GlanceUp => (4, 0),
                };
                w.write_u8(kind)?;
                w.write_i8(steps)?;
            }
            Self::Status { session, shown, gap_ms, note } => {
                w.write_u8(MSG_STATUS)?;
                w.write_u8(session)?;
                w.write_u16(shown)?;
                w.write_u16(gap_ms)?;
                w.write_u8(note as u8)?;
            }
            Self::Motion { session, events, rate } => {
                w.write_u8(MSG_MOTION_NOW)?;
                w.write_u8(session)?;
                w.write_u8(events)?;
                w.write_u8(rate)?;
            }
        }
        Ok(w.pos())
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        let mut r = Reader::new(buf);
        if r.read_u8()? != PROTOCOL_VERSION {
            return Err(ProtoError::UnsupportedVersion);
        }
        if r.read_u8()? != APP_TAG_HOSTED {
            return Err(ProtoError::InvalidTag);
        }
        match r.read_u8()? {
            MSG_OPEN => Ok(Self::Open { id: r.read_u16()?, session: r.read_u8()? }),
            MSG_INPUT => {
                let session = r.read_u8()?;
                let input = match (r.read_u8()?, r.read_i8()?) {
                    (1, steps) => HostedInput::Turn(steps),
                    (2, _) => HostedInput::Press,
                    (3, _) => HostedInput::Nod,
                    (4, _) => HostedInput::GlanceUp,
                    _ => return Err(ProtoError::InvalidTag),
                };
                Ok(Self::Input { session, input })
            }
            MSG_STATUS => Ok(Self::Status {
                session: r.read_u8()?,
                shown: r.read_u16()?,
                gap_ms: r.read_u16()?,
                note: match r.read_u8()? {
                    0 => StatusNote::Fine,
                    1 => StatusNote::Resend,
                    2 => StatusNote::Refused,
                    3 => StatusNote::Asking,
                    _ => return Err(ProtoError::InvalidTag),
                },
            }),
            MSG_MOTION_NOW => Ok(Self::Motion { session: r.read_u8()?, events: r.read_u8()?, rate: r.read_u8()? }),
            _ => Err(ProtoError::InvalidTag),
        }
    }
}

// ---------------------------------------------------------------------------
// The display list
// ---------------------------------------------------------------------------

/// How bright: the four tiers of the glasses' design, quietest first.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Trace = 0,
    Quiet = 1,
    Text = 2,
    Peak = 3,
}

impl Tone {
    const fn from_bits(bits: u8) -> Self {
        match bits & 3 {
            0 => Self::Trace,
            1 => Self::Quiet,
            2 => Self::Text,
            _ => Self::Peak,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left = 0,
    Center = 1,
    Right = 2,
}

/// One drawing command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op<'a> {
    /// `y` is the middle of the line; `size` is 16, 19 or 22.
    Text { x: i16, y: i16, size: u8, align: Align, tone: Tone, text: &'a str },
    /// Large stroke numerals (`0`-`9`, `:`, `.`, `-` and space), `y` their top, 16 to 120 high.
    Numerals { x: i16, y: i16, height: u8, align: Align, tone: Tone, text: &'a str },
    /// `width` 2 to 6, as for every stroke here: the display has no 1-pixel lines.
    Line { x0: i16, y0: i16, x1: i16, y1: i16, width: u8, tone: Tone },
    /// An outline; there are no filled boxes.
    Rect { x: i16, y: i16, w: i16, h: i16, radius: u8, width: u8, tone: Tone },
    /// Degrees clockwise from the right; a sweep of 360 is a circle.
    Arc { cx: i16, cy: i16, r: i16, start: i16, sweep: i16, width: u8, tone: Tone },
    /// A filled dot, radius 1 to 12.
    Dot { cx: i16, cy: i16, r: u8, tone: Tone },
    /// One of the glasses' own icons, 16 to 96 across. An id they do not have draws nothing.
    Icon { cx: i16, cy: i16, size: u8, id: u8, tone: Tone },
    /// A picture of 1 or 2 bits a pixel, rows padded to whole bytes, first pixel in the high
    /// bits. One bit: lit pixels have `tone`. Two bits: 0 is clear, 1 to 3 are quiet, text, peak.
    Bitmap { x: i16, y: i16, w: u8, h: u8, bits: u8, tone: Tone, data: &'a [u8] },
    /// Only what falls inside is drawn from here on, until the next clip or `Unclip`.
    Clip { x: i16, y: i16, w: i16, h: i16 },
    Unclip,
    /// The corner brackets of what is chosen.
    Brackets { x: i16, y: i16, w: i16, h: i16, tone: Tone },
}

const OP_TEXT: u8 = 1;
const OP_NUMERALS: u8 = 2;
const OP_LINE: u8 = 3;
const OP_RECT: u8 = 4;
const OP_ARC: u8 = 5;
const OP_DOT: u8 = 6;
const OP_ICON: u8 = 7;
const OP_BITMAP: u8 = 8;
const OP_CLIP: u8 = 9;
const OP_UNCLIP: u8 = 10;
const OP_BRACKETS: u8 = 11;

const SIZES: [u8; 3] = [16, 19, 22];

/// Across and down, neither below `least`.
#[inline(never)]
fn pair(r: &mut Reader<'_>, least: i16) -> Result<(i16, i16), ProtoError> {
    Ok((measure(r, least)?, measure(r, least)?))
}

fn place(r: &mut Reader<'_>) -> Result<(i16, i16), ProtoError> {
    pair(r, -MAX_COORD)
}

fn extent(r: &mut Reader<'_>) -> Result<(i16, i16), ProtoError> {
    pair(r, 0)
}

fn measure(r: &mut Reader<'_>, least: i16) -> Result<i16, ProtoError> {
    let v = r.read_i16()?;
    if (least..=MAX_COORD).contains(&v) { Ok(v) } else { Err(ProtoError::InvalidTag) }
}

fn within(v: u8, low: u8, high: u8) -> Result<u8, ProtoError> {
    if (low..=high).contains(&v) { Ok(v) } else { Err(ProtoError::InvalidTag) }
}

fn align_of(bits: u8) -> Result<Align, ProtoError> {
    match bits & 3 {
        0 => Ok(Align::Left),
        1 => Ok(Align::Center),
        2 => Ok(Align::Right),
        _ => Err(ProtoError::InvalidTag),
    }
}

/// A stroke's byte: the tone in the low two bits, the width above.
fn stroke(r: &mut Reader<'_>) -> Result<(u8, Tone), ProtoError> {
    let b = r.read_u8()?;
    Ok((within(b >> 2, 2, 6)?, Tone::from_bits(b)))
}

fn tone(r: &mut Reader<'_>) -> Result<Tone, ProtoError> {
    Ok(Tone::from_bits(within(r.read_u8()?, 0, 3)?))
}

/// A short text: its length in one byte, then UTF-8 with no control characters.
fn text<'a>(r: &mut Reader<'a>, most: usize) -> Result<&'a str, ProtoError> {
    let len = r.read_u8()? as usize;
    if len > most {
        return Err(ProtoError::BufferTooSmall);
    }
    let text = core::str::from_utf8(r.read_exact(len)?).map_err(|_| ProtoError::InvalidUtf8)?;
    if text.bytes().any(|b| b < 0x20 || b == 0x7F) { Err(ProtoError::InvalidTag) } else { Ok(text) }
}

/// Bytes in one row of a picture.
const fn row_bytes(w: u8, bits: u8) -> usize {
    (w as usize * bits as usize).div_ceil(8)
}

impl<'a> Op<'a> {
    fn read(r: &mut Reader<'a>) -> Result<Self, ProtoError> {
        Ok(match r.read_u8()? {
            OP_TEXT => {
                let ((x, y), style) = (place(r)?, r.read_u8()?);
                let size = *SIZES.get((style >> 2 & 3) as usize).ok_or(ProtoError::InvalidTag)?;
                Self::Text { x, y, size, align: align_of(style >> 4)?, tone: Tone::from_bits(style), text: text(r, MAX_TEXT_BYTES)? }
            }
            OP_NUMERALS => {
                let ((x, y), height, style) = (place(r)?, within(r.read_u8()?, 16, 120)?, r.read_u8()?);
                let text = text(r, MAX_NUMERALS)?;
                if !text.bytes().all(|b| b.is_ascii_digit() || b":.- ".contains(&b)) {
                    return Err(ProtoError::InvalidTag);
                }
                Self::Numerals { x, y, height, align: align_of(style >> 4)?, tone: Tone::from_bits(style), text }
            }
            OP_LINE => {
                let ((x0, y0), (x1, y1)) = (place(r)?, place(r)?);
                let (width, tone) = stroke(r)?;
                Self::Line { x0, y0, x1, y1, width, tone }
            }
            OP_RECT => {
                let ((x, y), (w, h), radius) = (place(r)?, extent(r)?, r.read_u8()?);
                let (width, tone) = stroke(r)?;
                Self::Rect { x, y, w, h, radius, width, tone }
            }
            OP_ARC => {
                let ((cx, cy), radius, start, sweep) = (place(r)?, measure(r, 0)?, r.read_i16()?, r.read_i16()?);
                if !(1..=400).contains(&radius) || !(-360..=360).contains(&start) || !(-360..=360).contains(&sweep) {
                    return Err(ProtoError::InvalidTag);
                }
                let (width, tone) = stroke(r)?;
                Self::Arc { cx, cy, r: radius, start, sweep, width, tone }
            }
            OP_DOT => {
                let (cx, cy) = place(r)?;
                Self::Dot { cx, cy, r: within(r.read_u8()?, 1, 12)?, tone: tone(r)? }
            }
            OP_ICON => {
                let (cx, cy) = place(r)?;
                Self::Icon { cx, cy, size: within(r.read_u8()?, 16, 96)?, id: r.read_u8()?, tone: tone(r)? }
            }
            OP_BITMAP => {
                let (x, y) = place(r)?;
                let (w, h) = (within(r.read_u8()?, 1, MAX_BITMAP_SIDE)?, within(r.read_u8()?, 1, MAX_BITMAP_SIDE)?);
                let (bits, tone) = (within(r.read_u8()?, 1, 2)?, tone(r)?);
                Self::Bitmap { x, y, w, h, bits, tone, data: r.read_exact(row_bytes(w, bits) * h as usize)? }
            }
            OP_CLIP => {
                let ((x, y), (w, h)) = (place(r)?, extent(r)?);
                Self::Clip { x, y, w, h }
            }
            OP_UNCLIP => Self::Unclip,
            OP_BRACKETS => {
                let ((x, y), (w, h)) = (place(r)?, extent(r)?);
                Self::Brackets { x, y, w, h, tone: tone(r)? }
            }
            _ => return Err(ProtoError::InvalidTag),
        })
    }
}

/// The runs of equal lit pixels of a picture, top to bottom: `emit(x, y, length, level)` with
/// the pixel's value, 1 to 3.
pub fn bitmap_runs(w: u8, h: u8, bits: u8, data: &[u8], emit: &mut dyn FnMut(u8, u8, u8, u8)) {
    let row = row_bytes(w, bits);
    let level = |x: u8, y: u8| -> u8 {
        let bit = x as usize * bits as usize;
        let byte = data.get(y as usize * row + bit / 8).copied().unwrap_or(0);
        byte >> (8 - bits as usize - bit % 8) & if bits == 1 { 1 } else { 3 }
    };
    for y in 0..h {
        let mut x = 0;
        while x < w {
            let v = level(x, y);
            let from = x;
            while x < w && level(x, y) == v {
                x += 1;
            }
            if v != 0 {
                emit(from, y, x - from, v);
            }
        }
    }
}

/// The commands of a display list, in order. Ends at the first that cannot be read: a list
/// that passed [`check_frame`] has none.
pub struct Ops<'a>(Reader<'a>);

impl<'a> Ops<'a> {
    pub fn new(frame: &'a [u8]) -> Self {
        let mut r = Reader::new(frame);
        match r.read_u8() {
            Ok(FRAME_VERSION) => Self(r),
            _ => Self(Reader::new(&[])),
        }
    }
}

impl<'a> Iterator for Ops<'a> {
    type Item = Op<'a>;

    fn next(&mut self) -> Option<Op<'a>> {
        if self.0.is_empty() { None } else { Op::read(&mut self.0).ok() }
    }
}

/// What a command costs to draw, in the units of [`MAX_COST`]: at least what it really takes.
pub fn cost(op: &Op<'_>) -> usize {
    match op {
        Op::Text { text, .. } => 3 + text.chars().count(),
        Op::Numerals { text, .. } => 37 * text.len(),
        Op::Line { .. } | Op::Dot { .. } => 8,
        Op::Rect { .. } | Op::Arc { .. } => 14,
        Op::Icon { .. } => 92,
        Op::Brackets { .. } => 100,
        Op::Bitmap { w, h, bits, data, .. } => {
            // One rectangle for each run of lit pixels.
            let mut runs = 0;
            bitmap_runs(*w, *h, *bits, data, &mut |_, _, _, _| runs += 1);
            1 + 2 * runs
        }
        Op::Clip { .. } | Op::Unclip => 1,
    }
}

/// Read a whole display list and hold it to every limit. Nothing is drawn that has not passed.
pub fn check_frame(frame: &[u8]) -> Result<(), ProtoError> {
    if frame.len() > MAX_FRAME_BYTES {
        return Err(ProtoError::BufferTooSmall);
    }
    let mut r = Reader::new(frame);
    if r.read_u8()? != FRAME_VERSION {
        return Err(ProtoError::UnsupportedVersion);
    }
    let (mut ops, mut spent) = (0, 0);
    while !r.is_empty() {
        ops += 1;
        spent += cost(&Op::read(&mut r)?);
        if ops > MAX_OPS || spent > MAX_COST {
            return Err(ProtoError::BufferTooSmall);
        }
    }
    Ok(())
}

/// Writes display lists: for the desktop simulator and tests. Lens has its own in Swift.
pub struct FrameWriter<'a>(Writer<'a>);

impl<'a> FrameWriter<'a> {
    pub fn new(out: &'a mut [u8]) -> Result<Self, ProtoError> {
        let mut w = Writer::new(out);
        w.write_u8(FRAME_VERSION)?;
        Ok(Self(w))
    }

    pub fn finish(self) -> usize {
        self.0.pos()
    }

    pub fn push(&mut self, op: Op<'_>) -> Result<(), ProtoError> {
        let w = &mut self.0;
        fn points(w: &mut Writer<'_>, tag: u8, points: &[i16]) -> Result<(), ProtoError> {
            w.write_u8(tag)?;
            points.iter().try_for_each(|v| w.write_i16(*v))
        }
        fn words(w: &mut Writer<'_>, text: &str) -> Result<(), ProtoError> {
            w.write_u8(u8::try_from(text.len()).map_err(|_| ProtoError::BufferTooSmall)?)?;
            w.write_raw(text.as_bytes())
        }
        match op {
            Op::Text { x, y, size, align, tone, text } => {
                let size = SIZES.iter().position(|s| *s == size).ok_or(ProtoError::InvalidTag)? as u8;
                points(w, OP_TEXT, &[x, y])?;
                w.write_u8(tone as u8 | size << 2 | (align as u8) << 4)?;
                words(w, text)
            }
            Op::Numerals { x, y, height, align, tone, text } => {
                points(w, OP_NUMERALS, &[x, y])?;
                w.write_u8(height)?;
                w.write_u8(tone as u8 | (align as u8) << 4)?;
                words(w, text)
            }
            Op::Line { x0, y0, x1, y1, width, tone } => {
                points(w, OP_LINE, &[x0, y0, x1, y1])?;
                w.write_u8(tone as u8 | width << 2)
            }
            Op::Rect { x, y, w: wide, h, radius, width, tone } => {
                points(w, OP_RECT, &[x, y, wide, h])?;
                w.write_u8(radius)?;
                w.write_u8(tone as u8 | width << 2)
            }
            Op::Arc { cx, cy, r, start, sweep, width, tone } => {
                points(w, OP_ARC, &[cx, cy, r, start, sweep])?;
                w.write_u8(tone as u8 | width << 2)
            }
            Op::Dot { cx, cy, r, tone } => {
                points(w, OP_DOT, &[cx, cy])?;
                w.write_u8(r)?;
                w.write_u8(tone as u8)
            }
            Op::Icon { cx, cy, size, id, tone } => {
                points(w, OP_ICON, &[cx, cy])?;
                w.write_raw(&[size, id, tone as u8])
            }
            Op::Bitmap { x, y, w: wide, h, bits, tone, data } => {
                points(w, OP_BITMAP, &[x, y])?;
                w.write_raw(&[wide, h, bits, tone as u8])?;
                w.write_raw(data)
            }
            Op::Clip { x, y, w: wide, h } => points(w, OP_CLIP, &[x, y, wide, h]),
            Op::Unclip => w.write_u8(OP_UNCLIP),
            Op::Brackets { x, y, w: wide, h, tone } => {
                points(w, OP_BRACKETS, &[x, y, wide, h])?;
                w.write_u8(tone as u8)
            }
        }
    }
}

/// Part `index` of a display list, ready to send; `None` past the last.
pub fn frame_part(frame: &[u8], session: u8, rev: u16, index: u8) -> Option<HostedMessage> {
    if frame.is_empty() || frame.len() > MAX_FRAME_BYTES {
        return None;
    }
    let mut data = Vec::new();
    data.extend_from_slice(frame.chunks(FRAME_PART_BYTES).nth(index as usize)?).ok()?;
    let count = frame.len().div_ceil(FRAME_PART_BYTES) as u8;
    Some(HostedMessage::FramePart { session, rev, index, count, total: frame.len() as u16, data })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppPayload;

    fn every_op<'a>() -> [Op<'a>; 13] {
        [
            Op::Text { x: 270, y: 30, size: 22, align: Align::Center, tone: Tone::Peak, text: "Caf\u{e9} \u{b7} 3" },
            Op::Text { x: -4, y: 0, size: 16, align: Align::Right, tone: Tone::Trace, text: "" },
            Op::Numerals { x: 270, y: 60, height: 64, align: Align::Center, tone: Tone::Peak, text: "12:34.5" },
            Op::Line { x0: 56, y0: 180, x1: 484, y1: 180, width: 2, tone: Tone::Quiet },
            Op::Rect { x: 10, y: 10, w: 100, h: 40, radius: 8, width: 6, tone: Tone::Text },
            Op::Arc { cx: 100, cy: 100, r: 40, start: -90, sweep: 270, width: 4, tone: Tone::Peak },
            Op::Dot { cx: 5, cy: 6, r: 3, tone: Tone::Text },
            Op::Icon { cx: 30, cy: 40, size: 48, id: 3, tone: Tone::Peak },
            Op::Bitmap { x: 0, y: 0, w: 9, h: 2, bits: 1, tone: Tone::Peak, data: &[0xF0, 0x80, 0x0F, 0x00] },
            Op::Bitmap { x: 0, y: 0, w: 4, h: 1, bits: 2, tone: Tone::Trace, data: &[0b00_01_10_11] },
            Op::Clip { x: 0, y: 0, w: 540, h: 100 },
            Op::Unclip,
            Op::Brackets { x: 60, y: 60, w: 200, h: 40, tone: Tone::Peak },
        ]
    }

    fn list(ops: &[Op<'_>]) -> std::vec::Vec<u8> {
        let mut buf = [0u8; 4096];
        let mut w = FrameWriter::new(&mut buf).unwrap();
        ops.iter().for_each(|op| w.push(*op).unwrap());
        let n = w.finish();
        buf[..n].to_vec()
    }

    #[test]
    fn every_drawing_command_survives_the_wire() {
        let ops = every_op();
        let frame = list(&ops);
        assert_eq!(check_frame(&frame), Ok(()));
        assert_eq!(Ops::new(&frame).collect::<std::vec::Vec<_>>(), ops);
    }

    #[test]
    fn a_list_cut_short_anywhere_or_damaged_never_panics_and_a_cut_one_is_refused() {
        let ops = every_op();
        let frame = list(&ops);
        let whole: std::vec::Vec<usize> = (0..=ops.len()).map(|n| list(&ops[..n]).len()).collect();
        for cut in 0..frame.len() {
            assert_eq!(check_frame(&frame[..cut]).is_ok(), whole.contains(&cut), "cut at {cut}");
        }
        for at in 0..frame.len() {
            for value in 0..=255u8 {
                let mut bad = frame.clone();
                bad[at] = value;
                let _ = check_frame(&bad);
                Ops::new(&bad).for_each(drop);
            }
        }
    }

    #[test]
    fn the_limits_hold() {
        let dot = Op::Dot { cx: 0, cy: 0, r: 1, tone: Tone::Peak };
        assert!(check_frame(&list(&[dot; MAX_OPS])).is_ok());
        assert!(check_frame(&list(&[dot; MAX_OPS + 1])).is_err());

        let long = "a".repeat(MAX_TEXT_BYTES);
        let longer = "a".repeat(MAX_TEXT_BYTES + 1);
        let text = |s| Op::Text { x: 0, y: 0, size: 16, align: Align::Left, tone: Tone::Text, text: s };
        assert!(check_frame(&list(&[text(&long)])).is_ok());
        assert!(check_frame(&list(&[text(&longer)])).is_err());
        assert!(check_frame(&list(&[text(&long); 6])).is_err(), "too much to draw in all");
        assert!(check_frame(&list(&[text("a\nb")])).is_err(), "control characters");

        // A chequered picture has a run for every second pixel.
        let brackets = Op::Brackets { x: 9, y: 9, w: 90, h: 90, tone: Tone::Peak };
        assert!(check_frame(&list(&[brackets; 9])).is_ok() && check_frame(&list(&[brackets; 10])).is_err());
        let chequered = [0xAAu8; 8 * 64];
        let picture = |h| Op::Bitmap { x: 0, y: 0, w: 64, h, bits: 1, tone: Tone::Peak, data: &chequered[..8 * h as usize] };
        assert!(check_frame(&list(&[picture(14)])).is_ok());
        assert!(check_frame(&list(&[picture(15)])).is_err());
        assert!(check_frame(&std::vec![1u8; MAX_FRAME_BYTES + 1]).is_err());
        for bad in [
            Op::Line { x0: 0, y0: 0, x1: MAX_COORD + 1, y1: 0, width: 2, tone: Tone::Peak },
            Op::Line { x0: 0, y0: 0, x1: 0, y1: 0, width: 1, tone: Tone::Peak },
            Op::Line { x0: 0, y0: 0, x1: 0, y1: 0, width: 7, tone: Tone::Peak },
            Op::Rect { x: 0, y: 0, w: -1, h: 4, radius: 0, width: 2, tone: Tone::Peak },
            Op::Arc { cx: 0, cy: 0, r: 0, start: 0, sweep: 10, width: 2, tone: Tone::Peak },
            Op::Arc { cx: 0, cy: 0, r: 9, start: 0, sweep: 361, width: 2, tone: Tone::Peak },
            Op::Dot { cx: 0, cy: 0, r: 13, tone: Tone::Peak },
            Op::Icon { cx: 0, cy: 0, size: 97, id: 0, tone: Tone::Peak },
            Op::Bitmap { x: 0, y: 0, w: 65, h: 1, bits: 1, tone: Tone::Peak, data: &[0; 9] },
            Op::Bitmap { x: 0, y: 0, w: 8, h: 1, bits: 4, tone: Tone::Peak, data: &[0; 4] },
            Op::Numerals { x: 0, y: 0, height: 40, align: Align::Left, tone: Tone::Peak, text: "12a" },
        ] {
            assert!(check_frame(&list(&[bad])).is_err(), "{bad:?}");
        }
        assert!(check_frame(&[FRAME_VERSION + 1]).is_err() && check_frame(&[]).is_err());
    }

    #[test]
    fn pictures_come_apart_into_runs() {
        let mut runs = std::vec::Vec::new();
        bitmap_runs(9, 2, 1, &[0xF0, 0x80, 0x0F, 0x00], &mut |x, y, n, v| runs.push((x, y, n, v)));
        assert_eq!(runs, [(0, 0, 4, 1), (8, 0, 1, 1), (4, 1, 4, 1)]);
        runs.clear();
        bitmap_runs(4, 1, 2, &[0b00_01_10_11], &mut |x, y, n, v| runs.push((x, y, n, v)));
        assert_eq!(runs, [(1, 0, 1, 1), (2, 0, 1, 2), (3, 0, 1, 3)]);
    }

    #[test]
    fn messages_survive_the_wire_and_fit_one_payload() {
        let mut buf = [0u8; crate::MAX_PAYLOAD_BYTES];
        let mut apps = Vec::new();
        for id in 0..MAX_APPS as u16 {
            let name = String::try_from("abcdefghijklmnopqrstuvwx").unwrap();
            apps.push(HostedApp { id: 1000 + id, icon: id as u8, name }).unwrap();
        }
        let frame: std::vec::Vec<u8> = (0..MAX_FRAME_BYTES).map(|i| i as u8).collect();
        let mut messages = std::vec![
            HostedMessage::Catalog(apps),
            HostedMessage::Catalog(Vec::new()),
            HostedMessage::Keepalive { session: 9 },
            HostedMessage::Close { session: 200 },
            HostedMessage::Motion { session: 3, events: NODS | GLANCES_UP, rate: 50 },
        ];
        let mut index = 0;
        while let Some(part) = frame_part(&frame, 3, 65_535, index) {
            messages.push(part);
            index += 1;
        }
        assert_eq!(index, 5);
        for message in messages {
            let n = AppPayload::Hosted(message.clone()).encode(&mut buf).unwrap();
            assert_eq!(AppPayload::decode(&buf[..n]), Ok(AppPayload::Hosted(message.clone())));
            assert_eq!(message.encode(&mut buf), Ok(n));
            for cut in 0..n {
                assert!(AppPayload::decode(&buf[..cut]).is_err());
            }
        }
        for reply in [
            HostedReply::Open { id: 0xABCD, session: 1 },
            HostedReply::Input { session: 1, input: HostedInput::Turn(-3) },
            HostedReply::Input { session: 1, input: HostedInput::Press },
            HostedReply::Input { session: 1, input: HostedInput::Nod },
            HostedReply::Input { session: 1, input: HostedInput::GlanceUp },
            HostedReply::Motion { session: 1, events: NODS, rate: 25 },
            HostedReply::Status { session: 255, shown: 7, gap_ms: 500, note: StatusNote::Refused },
        ] {
            let n = reply.encode(&mut buf).unwrap();
            assert_eq!(HostedReply::decode(&buf[..n]), Ok(reply));
        }
    }

    #[test]
    fn a_part_that_does_not_add_up_is_refused() {
        let mut buf = [0u8; crate::MAX_PAYLOAD_BYTES];
        let part = |index, count, total, len| HostedMessage::FramePart {
            session: 1, rev: 1, index, count, total, data: Vec::from_slice(&[0; FRAME_PART_BYTES][..len]).unwrap(),
        };
        let mut check = |m: HostedMessage| {
            let n = m.encode(&mut buf).unwrap();
            AppPayload::decode(&buf[..n]).is_ok()
        };
        assert!(check(part(0, 1, 10, 10)) && check(part(1, 2, 441, 1)));
        for (index, count, total, len) in
            [(1, 1, 10, 10), (0, 2, 10, 10), (0, 1, 10, 9), (0, 1, 0, 0), (0, 5, 2049, 440), (1, 2, 441, 2), (0, 1, 441, 440)]
        {
            assert!(!check(part(index, count, total, len)), "{index} of {count}, {len} of {total}");
        }
    }

    #[test]
    fn a_hosted_message_makes_no_event_larger() {
        // The glasses queue 24 decoded payloads: the largest kind sets the size of them all.
        assert!(size_of::<HostedMessage>() <= 456, "{}", size_of::<HostedMessage>());
    }
}
