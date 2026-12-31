//! Dashboards a person made in Lens, drawn by the glasses themselves (`creator/FORMAT.md`).
//!
//! What is kept here: the bytes of the one in use and of the one being looked at while it is
//! made ([`choose`], [`preview`]), both checked on the way in; and for home and one side page a
//! list of what to draw. Each widget has a mark of all it shows. A frame is wanted only when a
//! mark changes, and only the widgets whose marks changed are laid out again.
//!
//! The built-in home does not go through any of this.

mod facts;
mod lay;
#[cfg(test)]
mod tests;

use heapless::Vec;
use io_local_app_sdk::SystemSnapshot;
use io_local_layout::{CORNER, Kind, Layout, MAX_BYTES, MAX_PAGE_WIDGETS, NAME, Refused, SAFE, Widget};
use io_local_ui::stroke::{self, Glyph, tier};
use io_local_ui::{RectF, RenderBackend, StateHasher, StereoPainter, TextAlign};

use crate::board;
use crate::board::*;
pub use facts::Act;
use facts::Facts;
pub use lay::Hit;
use lay::{Op, lay, stroke_of};

/// Room for what one page draws, as a list. The fullest template takes 1.1 KB on a full day.
const LIST: usize = 3072;
/// Room for one widget's part of it: eight rows of a list with long words.
const PART: usize = 1536;

/// What the graphics chip's command list holds for one eye, for a backend that cannot say.
const ALL_WORDS: usize = 12_000;
/// What the brackets round what is chosen take, what clears the signs' place, and the marks at
/// the two edges with the names of what is there.
const BRACKET_WORDS: usize = 624;
const CLEAR_WORDS: usize = 80;
const EDGE_WORDS: usize = 640;

struct Held {
    bytes: [u8; MAX_BYTES],
    /// 0: none.
    len: u16,
    /// It shows what the phone plays, or depends on it.
    music: bool,
    /// The parts of what the phone says that it shows (`fresh::parts`).
    parts: u8,
}

impl Held {
    const NONE: Self = Self { bytes: [0; MAX_BYTES], len: 0, music: false, parts: 0 };

    fn take(&mut self, bytes: Option<&[u8]>) -> Result<(), Refused> {
        let Some(bytes) = bytes else {
            (self.len, self.music, self.parts) = (0, false, 0);
            return Ok(());
        };
        let layout = io_local_layout::check(bytes)?;
        (self.music, self.parts) = (layout.follows_music(), crate::fresh::parts(&layout));
        self.bytes[..bytes.len()].copy_from_slice(bytes);
        self.len = bytes.len() as u16;
        Ok(())
    }

    fn layout(&self) -> Option<Layout<'_>> {
        (self.len > 0).then(|| Layout::checked(&self.bytes[..self.len as usize]))
    }
}

/// One page's list of what to draw, and the marks it was made from.
struct Listed {
    /// Of which layout and page `marks` is; 0 for none.
    of: u32,
    /// What the marks were worked out from; when this is the same they are.
    from: u64,
    marks: [u32; MAX_PAGE_WIDGETS],
    /// The same for the list in `bytes`, which is made anew only when it is drawn.
    drawn_of: u32,
    drawn: [u32; MAX_PAGE_WIDGETS],
    /// Where each widget's part ends, and the words of the command list it takes.
    ends: [u16; MAX_PAGE_WIDGETS],
    words: [u16; MAX_PAGE_WIDGETS],
    bytes: [u8; LIST],
}

impl Listed {
    const NONE: Self = Self {
        of: 0,
        from: 0,
        marks: [0; MAX_PAGE_WIDGETS],
        drawn_of: 0,
        drawn: [0; MAX_PAGE_WIDGETS],
        ends: [0; MAX_PAGE_WIDGETS],
        words: [0; MAX_PAGE_WIDGETS],
        bytes: [0; LIST],
    };
}

struct State {
    chosen: Held,
    preview: Held,
    /// The page a preview shows in the place of home.
    preview_page: u8,
    /// Goes up whenever another layout comes into use.
    stamp: u32,
    /// Home, and the side page in view.
    pages: [Listed; 2],
    part: [u8; PART],
    /// Widgets laid out since the start, for the tests and the log.
    laid: u32,
    /// Widgets the last frame had no room for.
    left_out: u8,
    /// A page has been drawn since this was last asked.
    drew: bool,
}

// As the board is: one core, and tasks that take turns.
static mut STATE: State =
    State { chosen: Held::NONE, preview: Held::NONE, preview_page: 0, stamp: 0, pages: [Listed::NONE; 2], part: [0; PART], laid: 0, left_out: 0, drew: false };

fn state() -> &'static State {
    unsafe { &*core::ptr::addr_of!(STATE) }
}

fn state_mut() -> &'static mut State {
    unsafe { &mut *core::ptr::addr_of_mut!(STATE) }
}

/// The lists alone: a layout read from beside them stays borrowed meanwhile.
fn list_mut(slot: usize) -> &'static mut Listed {
    unsafe { &mut *core::ptr::addr_of_mut!(STATE.pages[slot & 1]) }
}

fn part_mut() -> &'static mut [u8; PART] {
    unsafe { &mut *core::ptr::addr_of_mut!(STATE.part) }
}

/// Puts a stored dashboard in the place of the built-in home, or with `None` has that back. One
/// that does not pass the check changes nothing.
pub fn choose(bytes: Option<&[u8]>) -> Result<(), Refused> {
    let state = state_mut();
    state.chosen.take(bytes)?;
    state.stamp = state.stamp.wrapping_add(1);
    Ok(())
}

/// Shows a dashboard that is being made in the place of home, until `None`. `page`: which of its
/// pages, 0 for home. It is not stored.
pub fn preview(bytes: Option<&[u8]>, page: u8) -> Result<(), Refused> {
    let state = state_mut();
    state.preview.take(bytes)?;
    state.preview_page = state.preview.layout().and_then(|layout| layout.page(page)).map_or(0, |_| page);
    state.stamp = state.stamp.wrapping_add(1);
    Ok(())
}

pub fn previewing() -> bool {
    state().preview.len > 0
}

/// Whether a stored dashboard is in the place of the built-in home.
pub fn chosen() -> bool {
    state().chosen.len > 0
}

/// The name of the dashboard in use, "" for the built-in one.
pub fn name() -> heapless::String<NAME> {
    let mut out = heapless::String::new();
    let _ = out.push_str(state().chosen.layout().map_or("", |layout| layout.name()));
    out
}

/// Whether what the phone plays is wanted: by the dashboard in use or the one being looked at,
/// and by the one in use, which stays. While neither shows it, the phone is not asked for it.
pub fn wants_music() -> (bool, bool) {
    let state = state();
    (state.chosen.music || state.preview.music, state.chosen.music)
}

/// Widgets laid out since the start, and those the last frame had no room for.
pub fn counts() -> (u32, u8) {
    (state().laid, state().left_out)
}

/// Whether a made page was drawn since this was last asked.
pub fn drew() -> bool {
    core::mem::take(&mut state_mut().drew)
}

/// Whether a made dashboard is what home shows.
pub fn shown() -> bool {
    is_home()
}

fn layout() -> Option<Layout<'static>> {
    let state = state();
    state.preview.layout().or_else(|| state.chosen.layout())
}

/// The page that is home now: 0, or the one being looked at while it is made.
pub(crate) fn home_page() -> u8 {
    if previewing() { state().preview_page } else { 0 }
}

/// Whether a made dashboard is home now. While a route runs the driving screen is, unless the
/// dashboard's own home shows the route, or it is being made.
pub(crate) fn is_home() -> bool {
    layout().is_some_and(|layout| previewing() || board().drive().is_empty() || layout.page(0).is_some_and(|page| layout.follows_route(page)))
}

/// Whether the dashboard in use has a page of its own to the left (1) or right (2).
pub(crate) fn has_page(which: u8) -> bool {
    !previewing() && layout().is_some_and(|layout| layout.page(which).is_some())
}

/// Tells the widgets of a page that show something now: each one's place on the page, itself,
/// and whether it is the page's one urgent thing.
fn each(layout: &Layout<'_>, which: u8, facts: &Facts<'_>, mut tell: impl FnMut(usize, &Widget, Option<bool>)) {
    let Some(page) = layout.page(which) else { return };
    let mut claimed = false;
    for at in 0..page.count.min(MAX_PAGE_WIDGETS as u8) {
        let Some(widget) = layout.widget(page.first.saturating_add(at)) else { continue };
        let on = widget.when.is_none_or(|when| layout.holds(when, &mut |field| facts.known(field)));
        let hot = on && !claimed && facts.urgent(layout, &widget);
        claimed |= hot;
        tell(at as usize, &widget, on.then_some(hot));
    }
}

fn hash_op(hasher: &mut StateHasher, op: &Op<'_>) {
    let mut out = [0u8; 300];
    let len = put(op, &mut out).unwrap_or(0);
    hasher.write_bytes(&out[..len]);
}

/// All that a page can show depends on, but for the page itself: when this is as it was, so is
/// every mark.
fn source(sys: &SystemSnapshot, struck: Option<&str>) -> u64 {
    let board = board();
    let mut hasher = StateHasher::new();
    hasher.write_u32(board.revision());
    hasher.write_u32(crate::music::count());
    for at in 0..DATA_CARDS {
        hasher.write_bool(board.data_card(at).is_some_and(|card| card.old));
    }
    hasher.write_u16(sys.year);
    for byte in [sys.month, sys.day, sys.weekday, sys.hour, sys.minute, sys.battery_left_pct, sys.battery_right_pct, sys.phone_battery_pct, sys.ble_connected as u8, sys.clock_known as u8] {
        hasher.write_u8(byte);
    }
    // A timer is told in whole minutes, and in seconds for its last one.
    hasher.write_u32(board.timer(uptime_ms()).map_or(u32::MAX, |(left, ..)| if left > 60 { left.div_ceil(60) << 8 } else { left }));
    for notice in board.notices() {
        hasher.write_bool(notice.age_min(sys.hour as u16 * 60 + sys.minute as u16) >= DAY_MIN);
    }
    hasher.write_str(struck.unwrap_or(""));
    hasher.finish()
}

/// Works out the marks of a page again if anything they come from has changed. Returns one mark
/// of all of them.
pub(crate) fn refresh(slot: usize, which: u8, sys: &SystemSnapshot, struck: Option<&str>) -> u64 {
    let Some(layout) = layout() else { return 0 };
    let of = state().stamp << 2 | which as u32 | 1 << 31;
    let from = source(sys, struck);
    let listed = list_mut(slot);
    if listed.of != of || listed.from != from {
        (listed.of, listed.from) = (of, from);
        let facts = Facts::new(board(), sys, struck);
        listed.marks = [0; MAX_PAGE_WIDGETS];
        each(&layout, which, &facts, |at, widget, on| {
            let Some(hot) = on else { return };
            // Laid out as if letters had no width, nothing is cut short: all of the words count.
            let mut mark = StateHasher::new();
            mark.write_bool(hot);
            lay(&layout, widget, &facts, hot, &|_, _| 0.0, &mut |op| hash_op(&mut mark, &op), &mut |_| {});
            listed.marks[at] = (mark.finish() as u32).max(1);
        });
    }
    let mut all = StateHasher::new();
    all.write_u32(of);
    for mark in &listed.marks {
        all.write_u32(*mark);
    }
    all.finish()
}

/// What the crown can choose on a page: the widgets in their order, the rows of each from the top.
/// What opens the Agents page is passed over where there are no agents to show.
pub(crate) type Hits = Vec<(u8, u8, Hit), 40>;

pub(crate) fn hits(which: u8, sys: &SystemSnapshot, struck: Option<&str>) -> Hits {
    let mut out = Hits::new();
    let Some(layout) = layout() else { return out };
    let facts = Facts::new(board(), sys, struck);
    each(&layout, which, &facts, |at, widget, on| {
        if on.is_some() && widget.press != io_local_layout::Press::None {
            let mut row = 0;
            lay(&layout, widget, &facts, false, &|_, _| 0.0, &mut |_| {}, &mut |hit| {
                if sys.agents || !matches!(hit.act, Act::Agent(_) | Act::Agents) {
                    let _ = out.push((at as u8, row, hit));
                }
                row += 1;
            });
        }
    });
    out
}

// The list of what to draw, as bytes: which kind of thing, its numbers, and its words last.

fn put(op: &Op<'_>, out: &mut [u8]) -> Option<usize> {
    let mut at = 0;
    let mut add = |bytes: &[u8]| {
        let place = out.get_mut(at..at + bytes.len())?;
        place.copy_from_slice(bytes);
        at += bytes.len();
        Some(())
    };
    match *op {
        Op::Text { x, row, size, tone, words } => {
            add(&[0, x.to_le_bytes()[0], x.to_le_bytes()[1], row, size, tone, words.len() as u8])?;
            add(words.as_bytes())?;
        }
        Op::Numerals { x, y, h, tone, words } => {
            add(&[1, x.to_le_bytes()[0], x.to_le_bytes()[1], y, h, tone, words.len() as u8])?;
            add(words.as_bytes())?;
        }
        Op::Icon { glyph, x, y, size, tone } => {
            add(&[2, glyph as u8, size, tone])?;
            add(&x.to_le_bytes())?;
            add(&y.to_le_bytes())?;
        }
        Op::Bar { x, y, w, h, tone } => {
            add(&[3, y, h, tone])?;
            add(&x.to_le_bytes())?;
            add(&w.to_le_bytes())?;
        }
        Op::Circle { x, y, r, w, tone } => {
            add(&[4, w, tone])?;
            for number in [x, y, r as i16] {
                add(&number.to_le_bytes())?;
            }
        }
        Op::Arc { x, y, r, from, sweep, w, tone } => {
            add(&[5, w, tone])?;
            for number in [x, y, r as i16, from, sweep as i16] {
                add(&number.to_le_bytes())?;
            }
        }
        Op::Line { from, to, w, tone } => {
            add(&[6, w, tone])?;
            for number in [from.0, from.1, to.0, to.1] {
                add(&number.to_le_bytes())?;
            }
        }
    }
    Some(at)
}

/// The next thing of a list, and what is left of it.
fn take(bytes: &[u8]) -> Option<(Op<'_>, &[u8])> {
    let b = |at: usize| bytes.get(at).copied();
    let n = |at: usize| Some(i16::from_le_bytes([b(at)?, b(at + 1)?]));
    let words = |at: usize| {
        let end = at + 1 + b(at)? as usize;
        Some((core::str::from_utf8(bytes.get(at + 1..end)?).ok()?, end))
    };
    let (op, end) = match b(0)? {
        0 => {
            let (words, end) = words(6)?;
            (Op::Text { x: n(1)?, row: b(3)?, size: b(4)?, tone: b(5)?, words }, end)
        }
        1 => {
            let (words, end) = words(6)?;
            (Op::Numerals { x: n(1)?, y: b(3)?, h: b(4)?, tone: b(5)?, words }, end)
        }
        2 => (Op::Icon { glyph: *Glyph::ALL.get(b(1)? as usize)?, size: b(2)?, tone: b(3)?, x: n(4)?, y: n(6)? }, 8),
        3 => (Op::Bar { y: b(1)?, h: b(2)?, tone: b(3)?, x: n(4)?, w: n(6)? as u16 }, 8),
        4 => (Op::Circle { w: b(1)?, tone: b(2)?, x: n(3)?, y: n(5)?, r: n(7)? as u16 }, 9),
        5 => (Op::Arc { w: b(1)?, tone: b(2)?, x: n(3)?, y: n(5)?, r: n(7)? as u16, from: n(9)?, sweep: n(11)? as u16 }, 13),
        6 => (Op::Line { w: b(1)?, tone: b(2)?, from: (n(3)?, n(5)?), to: (n(7)?, n(9)?) }, 11),
        _ => return None,
    };
    Some((op, bytes.get(end..)?))
}

/// About how many words of the graphics chip's command list a thing takes; a test holds this
/// against the real encoder. Never less than it does.
fn cost(op: &Op<'_>) -> usize {
    const ICONS: [u16; 17] = [746, 218, 808, 386, 626, 608, 370, 346, 684, 626, 160, 258, 604, 266, 480, 160, 160];
    match op {
        Op::Text { words, .. } => 22 + 24 * words.bytes().filter(|&byte| byte != b' ').count(),
        Op::Numerals { words, .. } => words
            .bytes()
            .map(|digit| match digit {
                b'0' => 364,
                b'2' | b'5' => 276,
                b'4' => 240,
                b'3' => 232,
                b'8' => 212,
                b'6' | b'9' => 186,
                _ => 160,
            })
            .sum(),
        Op::Icon { glyph, .. } => ICONS[*glyph as usize] as usize,
        Op::Bar { .. } => 54,
        Op::Line { .. } => 80,
        Op::Circle { w: 0, .. } => 74,
        Op::Circle { .. } => 106,
        Op::Arc { .. } => 130,
    }
}

/// Draws one thing with everything on the pixels it was laid out on.
fn draw<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, op: &Op<'_>) {
    let px = |tenths: i16| tenths as f32 / 10.0;
    match *op {
        Op::Text { x, row, size, tone, words } => {
            let y = row as f32 - painter.backend().baseline_below_middle(size);
            painter.draw_text(words, x as f32, y, size, tone, 255, TextAlign::Left);
        }
        Op::Numerals { x, y, h, tone, words } => {
            let s = stroke_of(h) as f32;
            let tall = h as f32 - s;
            let mut pen = 0.0;
            for (at, digit) in words.char_indices() {
                // Each one starts on a whole pixel, half a stroke in: all of its ink is in the box.
                let left = libm::floorf(x as f32 + pen + 0.5) + s / 2.0;
                stroke::draw_numerals(painter, &words[at..at + digit.len_utf8()], left, y as f32 + s / 2.0, tall, s, tone, TextAlign::Left);
                pen += (stroke::numeral_advance(digit) + stroke::NUMERAL_GAP) * tall;
            }
        }
        Op::Icon { glyph, x, y, size, tone } => stroke::draw_glyph(painter, glyph, px(x), px(y), size as f32, tone),
        Op::Bar { x, y, w, h, tone } => {
            // Its middle passes between two rows, so it covers `h` of them exactly.
            let middle = y as f32 + h as f32 / 2.0;
            painter.stroke_line(x as f32, middle, x as f32 + w as f32, middle, h as f32, false, tone, 255);
        }
        Op::Circle { x, y, r, w: 0, tone } => painter.fill_circle(px(x), px(y), px(r as i16), tone, 255),
        Op::Circle { x, y, r, w, tone } => painter.stroke_circle(px(x), px(y), px(r as i16), px(w as i16), tone, 255),
        Op::Arc { x, y, r, from, sweep, w, tone } => {
            painter.stroke_arc(px(x), px(y), px(r as i16), (from as f32).to_radians(), (sweep as f32).to_radians(), px(w as i16), tone, 255);
        }
        Op::Line { from, to, w, tone } => painter.stroke_line(px(from.0), px(from.1), px(to.0), px(to.1), px(w as i16), true, tone, 255),
    }
}

/// Brings a page's list up to date: only what changed is laid out again.
fn list_up<B: RenderBackend>(painter: &StereoPainter<'_, B>, slot: usize, which: u8, sys: &SystemSnapshot, struck: Option<&str>) {
    refresh(slot, which, sys, struck);
    let Some(layout) = layout() else { return };
    let (listed, part) = (list_mut(slot), part_mut());
    let mut laid = 0u32;
    if listed.drawn_of == listed.of && listed.drawn == listed.marks {
        return;
    }
    if listed.drawn_of != listed.of {
        listed.drawn = [0; MAX_PAGE_WIDGETS];
        listed.ends = [0; MAX_PAGE_WIDGETS];
        listed.words = [0; MAX_PAGE_WIDGETS];
    }
    let facts = Facts::new(board(), sys, struck);
    let measure = |text: &str, size: u8| painter.measure_text(text, size).0;
    // Once for what changed; if that does not fit beside the rest, once more from the first
    // widget on, and what then finds no room is left out.
    for afresh in [false, true] {
        let mut full = false;
        if afresh {
            listed.drawn = [0; MAX_PAGE_WIDGETS];
            listed.ends = [0; MAX_PAGE_WIDGETS];
            listed.words = [0; MAX_PAGE_WIDGETS];
        }
        each(&layout, which, &facts, |at, widget, on| {
            if listed.drawn[at] == listed.marks[at] {
                return;
            }
            let (mut len, mut words, mut fits) = (0, 0, true);
            if let Some(hot) = on {
                laid += 1;
                lay(&layout, widget, &facts, hot, &measure, &mut |op| {
                    match put(&op, &mut part[len..]) {
                        Some(more) => len += more,
                        None => fits = false,
                    }
                    words += cost(&op);
                }, &mut |_| {});
            }
            let from = if at == 0 { 0 } else { listed.ends[at - 1] as usize };
            let (to, end) = (listed.ends[at] as usize, listed.ends[MAX_PAGE_WIDGETS - 1] as usize);
            if !fits || end - (to - from) + len > LIST {
                full = true;
                (len, words) = (0, 0);
            }
            listed.bytes.copy_within(to..end, from + len);
            listed.bytes[from..from + len].copy_from_slice(&part[..len]);
            for end in &mut listed.ends[at..] {
                *end = (*end as usize - (to - from) + len) as u16;
            }
            listed.words[at] = words.min(u16::MAX as usize) as u16;
            listed.drawn[at] = listed.marks[at];
        });
        if !full {
            break;
        }
    }
    listed.drawn = listed.marks;
    listed.drawn_of = listed.of;
    unsafe { STATE.laid = STATE.laid.wrapping_add(laid) };
}

fn widget_at(layout: &Layout<'_>, which: u8, at: usize) -> Option<Widget> {
    let page = layout.page(which).filter(|page| at < page.count as usize)?;
    layout.widget(page.first.saturating_add(at as u8))
}

fn draw_list<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, mut left: &[u8]) {
    while let Some((op, rest)) = take(left) {
        draw(painter, &op);
        left = rest;
    }
}

/// Draws a page. `chosen`: the widget and row the crown is on. `edges`: there will be marks for
/// what is beside it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_page<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, slot: usize, which: u8, sys: &SystemSnapshot, struck: Option<&str>, chosen: Option<(u8, u8)>, edges: bool) {
    let Some(layout) = layout() else { return };
    list_up(painter, slot, which, sys, struck);
    let listed = &*list_mut(slot);
    let facts = Facts::new(board(), sys, struck);
    let mut boxes = [RectF::ZERO; MAX_PAGE_WIDGETS];
    let mut hot_at = MAX_PAGE_WIDGETS;
    each(&layout, which, &facts, |at, widget, on| {
        boxes[at] = RectF::new(widget.x as f32, widget.y as f32, widget.w as f32, widget.h as f32);
        if on == Some(true) {
            hot_at = at;
        }
    });
    // More than the command list has room for: lists lose rows from their ends, the last list
    // first, and if that is not enough the last widgets are left out. Never the urgent one or
    // the one the crown is on, and never a part of a row.
    let last: usize = signs(sys).iter().map(|&(glyph, tone)| cost(&Op::Icon { glyph, x: 0, y: 0, size: 18, tone })).sum::<usize>()
        + CLEAR_WORDS + edges as usize * EDGE_WORDS + chosen.is_some() as usize * BRACKET_WORDS + sys.words_above as usize;
    let room = painter.backend().room_words().unwrap_or(ALL_WORDS).saturating_sub(last);
    // What a banner covers takes none.
    let seen = |at: usize| listed.words[at] > 0 && boxes[at].bottom() > sys.covered_px as f32;
    let mut all: usize = (0..MAX_PAGE_WIDGETS).filter(|&at| seen(at)).map(|at| listed.words[at] as usize).sum();
    let mut rows = [0u8; MAX_PAGE_WIDGETS];
    let mut skip = 0u32;
    if all > room {
        let measure = |text: &str, size: u8| painter.measure_text(text, size).0;
        let chosen_row = |at: usize| chosen.filter(|chosen| chosen.0 as usize == at).map(|chosen| chosen.1);
        for at in (0..MAX_PAGE_WIDGETS).rev().filter(|&at| seen(at)) {
            let Some(mut widget) = widget_at(&layout, which, at).filter(|widget| matches!(widget.kind, Kind::List | Kind::Notes)) else { continue };
            let least = chosen_row(at).map_or(1, |row| row + 1);
            let before = listed.words[at] as usize;
            let mut words = before;
            while all - before + words > room && widget.rows > least {
                widget.rows -= 1;
                words = 0;
                lay(&layout, &widget, &facts, hot_at == at, &measure, &mut |op| words += cost(&op), &mut |_| {});
                rows[at] = widget.rows;
            }
            all = all - before + words;
        }
        for at in (0..MAX_PAGE_WIDGETS).rev() {
            if all <= room {
                break;
            }
            // (What is left of a list that lost rows is counted as whole: it goes anyway.)
            if at != hot_at && seen(at) && chosen_row(at).is_none() {
                skip |= 1 << at;
                all = all.saturating_sub(listed.words[at] as usize);
            }
        }
    }
    state_mut().drew = true;
    unsafe { STATE.left_out = (skip.count_ones() + rows.iter().filter(|&&rows| rows > 0).count() as u32) as u8 };
    let mut from = 0;
    for at in 0..MAX_PAGE_WIDGETS {
        let end = listed.ends[at] as usize;
        if skip & 1 << at == 0 && end > from {
            painter.push_clip(boxes[at]);
            if let Some(mut widget) = widget_at(&layout, which, at).filter(|_| rows[at] > 0) {
                widget.rows = rows[at];
                let part = part_mut();
                let mut len = 0;
                let measure = |text: &str, size: u8| painter.measure_text(text, size).0;
                lay(&layout, &widget, &facts, hot_at == at, &measure, &mut |op| len += put(&op, &mut part[len..]).unwrap_or(0), &mut |_| {});
                draw_list(painter, &part[..len]);
            } else {
                draw_list(painter, &listed.bytes[from..end]);
            }
            painter.pop_clip();
        }
        from = end;
    }
    if let Some((at, row)) = chosen
        && let Some(widget) = widget_at(&layout, which, at as usize)
    {
        let mut found = None;
        let mut count = 0;
        let measure = |text: &str, size: u8| painter.measure_text(text, size).0;
        lay(&layout, &widget, &facts, false, &measure, &mut |_| {}, &mut |hit| {
            if count == row {
                found = Some(hit);
            }
            count += 1;
        });
        if let Some(hit) = found {
            brackets(painter, widget.x as f32 - 6.0, hit.top as f32, (widget.x + widget.w) as f32 + 6.0, hit.bottom as f32);
        }
    }
}

fn brackets<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, x0: f32, y0: f32, x1: f32, y1: f32) {
    for (x, y, a, b) in [(x0, y0, 1.0, 1.0), (x1, y0, -1.0, 1.0), (x1, y1, -1.0, -1.0), (x0, y1, 1.0, -1.0)] {
        let corner = [(x + a * 9.0, y), (x + a * 2.0, y), (x, y + b * 2.0), (x, y + b * 9.0)];
        painter.stroke_polyline(&corner, 2.0, false, tier::PEAK, 255);
    }
}

/// The signs a page cannot do without, from the right: what the microphone is doing, a low
/// battery, no phone, an alarm nobody answered, and a small dim clock when something the dashboard
/// shows is old. (Its widgets fill their places to the edge, so there is one mark for them all,
/// where there is always room.)
fn signs(sys: &SystemSnapshot) -> Vec<(Glyph, u8), 4> {
    let board = board();
    let mode = board.text(FIELD_MODE).unwrap_or("");
    let mut out = Vec::new();
    if board.paused(sys.hour as u16 * 60 + sys.minute as u16).is_some() {
        let _ = out.push((Glyph::Pause, tier::TEXT));
    } else if mode.starts_with("REC") {
        let _ = out.push((Glyph::Mic, tier::TEXT));
    } else if mode.starts_with("LISTENING") {
        let _ = out.push((Glyph::Mic, tier::QUIET));
    }
    if sys.battery_left_pct.min(sys.battery_right_pct) < crate::home::LOW_BATTERY {
        let _ = out.push((Glyph::Battery, tier::TEXT));
    }
    if !sys.ble_connected || board.stale() != ("", "") {
        let _ = out.push((Glyph::LinkLost, tier::TEXT));
    }
    if sys.alarm_missed.is_some() {
        let _ = out.push((Glyph::Bell, tier::PEAK));
    }
    let state = state();
    let held = if state.preview.len > 0 { &state.preview } else { &state.chosen };
    if !out.is_full() && crate::fresh::any_old(held.parts) {
        let _ = out.push((Glyph::Timer, tier::QUIET));
    }
    out
}

/// A mark of what is drawn over every page, for the state hash.
pub(crate) fn signs_mark(sys: &SystemSnapshot, hasher: &mut StateHasher) {
    hasher.write_bool(previewing());
    for (glyph, tone) in signs(sys) {
        hasher.write_u8(glyph as u8);
        hasher.write_u8(tone);
    }
}

/// Draws the signs over cleared pixels, after everything else; and while a dashboard is being
/// made, a short dim line under the part a dashboard can use.
pub(crate) fn draw_signs<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot) {
    let signs = signs(sys);
    if !signs.is_empty() {
        let left = SAFE.2 as f32 - 26.0 * signs.len() as f32;
        painter.fill_rect(RectF::from_min_max(left, CORNER.1 as f32, CORNER.2 as f32, CORNER.3 as f32), 0.0, 0, 255);
        for (at, (glyph, tone)) in signs.iter().enumerate() {
            stroke::draw_glyph(painter, *glyph, SAFE.2 as f32 - 9.0 - 26.0 * at as f32, 26.0, 18.0, *tone);
        }
    }
    if previewing() {
        painter.stroke_line(250.0, 217.0, 290.0, 217.0, 2.0, false, tier::QUIET, 255);
    }
}

/// What the crown has chosen on a made page.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Choice {
    /// Page, widget, row.
    at: Option<(u8, u8, u8)>,
    idle_s: f32,
}

impl Choice {
    pub const NONE: Self = Self { at: None, idle_s: 0.0 };

    /// The widget and row the brackets are on, if they are on this page.
    pub fn on(&self, which: u8) -> Option<(u8, u8)> {
        self.at.filter(|at| at.0 == which).map(|at| (at.1, at.2))
    }

    /// A turn of the crown. True when it went on past the last row, with a new turn.
    pub fn turn(&mut self, back: bool, which: u8, hits: &Hits, rested: bool) -> bool {
        self.idle_s = 0.0;
        let place = |at: usize| hits.get(at).map(|hit| (which, hit.0, hit.1));
        let at = self.on(which).and_then(|on| hits.iter().position(|hit| (hit.0, hit.1) == on));
        let (next, past) = match (at, back) {
            (None, true) | (Some(0), true) => (None, false),
            (None, false) => (place(0), hits.is_empty()),
            (Some(at), true) => (place(at - 1), false),
            (Some(at), false) => (place(at + 1), at + 1 >= hits.len()),
        };
        if past && !rested {
            return false;
        }
        self.at = next;
        past
    }

    /// Lets go of what is chosen when the crown is left alone.
    pub fn tick(&mut self, dt_s: f32) {
        if self.at.is_some() && dt_s.is_finite() {
            self.idle_s += dt_s.max(0.0);
            if self.idle_s >= crate::focus::SELECT_IDLE_S {
                *self = Self::NONE;
            }
        }
    }

    /// Milliseconds until it is let go.
    pub fn look_in_ms(&self) -> Option<u32> {
        self.at.map(|_| ((crate::focus::SELECT_IDLE_S - self.idle_s).max(0.0) * 1000.0) as u32 + 20)
    }

    pub fn mark(&self, hasher: &mut StateHasher) {
        let (page, widget, row) = self.at.unwrap_or((u8::MAX, 0, 0));
        for byte in [page, widget, row] {
            hasher.write_u8(byte);
        }
    }
}
