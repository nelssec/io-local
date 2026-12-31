//! Where everything of a widget goes: its numerals, words, marks and lines, on whole pixels, as
//! `creator/src/glass.js` puts them in the picture the person who made the dashboard saw.
//!
//! [`lay`] says it as a list of [`Op`]s. Nothing is drawn here.

use core::fmt::Write;

use heapless::String;
use io_local_layout::{Align, BASELINE, Holds, Kind, LINE, Layout, Press, SIZES, Tier, Widget, field, holds};
use io_local_ui::stroke::{self, Glyph, tier};

use super::facts::{Act, Facts, Mark, Row, ago, fold, span};
use crate::board::*;
use crate::home;

/// One thing to draw. Places of shapes are in tenths of a pixel, so that a page's list stays
/// small; words, numerals and straight lines are on whole pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Op<'a> {
    /// Words from `x`, standing on row `row`.
    Text { x: i16, row: u8, size: u8, tone: u8, words: &'a str },
    /// Numerals whose ink fills `h` rows from `y`.
    Numerals { x: i16, y: u8, h: u8, tone: u8, words: &'a str },
    Icon { glyph: Glyph, x: i16, y: i16, size: u8, tone: u8 },
    /// A level or upright line with square ends.
    Bar { x: i16, y: u8, w: u16, h: u8, tone: u8 },
    /// A circle's line `w` wide, or all of it when `w` is 0.
    Circle { x: i16, y: i16, r: u16, w: u8, tone: u8 },
    /// Part of one, in degrees.
    Arc { x: i16, y: i16, r: u16, from: i16, sweep: u16, w: u8, tone: u8 },
    /// A line with round ends.
    Line { from: (i16, i16), to: (i16, i16), w: u8, tone: u8 },
}

/// What the crown can choose: the rows of its brackets, and what a press on it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub top: u8,
    pub bottom: u8,
    pub act: Act,
}

pub(crate) type Measure<'a> = &'a dyn Fn(&str, u8) -> f32;

const fn tone_of(tier: Tier) -> u8 {
    match tier {
        Tier::Trace => tier::TRACE,
        Tier::Quiet => tier::QUIET,
        Tier::Text => tier::TEXT,
        Tier::Peak => tier::PEAK,
    }
}

/// The stroke of numerals `h` tall, in whole pixels.
pub(crate) const fn stroke_of(h: u8) -> u8 {
    ((190 * h as u32 + 9000) / 4000) as u8
}

/// How wide numerals `h` tall are, ink and all.
fn numerals_wide(words: &str, h: u8) -> i16 {
    let s = stroke_of(h);
    libm::ceilf(stroke::numerals_width(words, (h - s) as f32) - 0.001) as i16 + s as i16
}

fn tenths(px: f32) -> i16 {
    libm::roundf(px * 10.0) as i16
}

/// `words` as they fit `width`, and whether "..." has to follow them.
fn cut<'t>(measure: Measure<'_>, words: &'t str, size: u8, width: f32) -> (&'t str, bool) {
    let dots = measure("...", size);
    let (mut wide, mut fits) = (0.0, 0);
    for (at, _) in words.char_indices() {
        if wide + dots <= width {
            fits = at;
        }
        wide += measure(&words[at..at + 1], size);
    }
    if wide <= width { (words, false) } else { (words[..fits].trim_end(), true) }
}

struct Pen<'o, 'm> {
    out: &'o mut dyn FnMut(Op<'_>),
    measure: Measure<'m>,
}

impl Pen<'_, '_> {
    fn wide(&self, words: &str, size: u8) -> f32 {
        (self.measure)(words, size)
    }

    /// Words on the line whose top is at `y`.
    fn text(&mut self, words: &str, x: f32, y: u8, size: u8, tone: u8, align: Align) {
        if words.is_empty() {
            return;
        }
        let x = match align {
            Align::Left => x,
            Align::Center => x - self.wide(words, size) / 2.0,
            Align::Right => x - self.wide(words, size),
        };
        // Halves go up, as in the reference.
        let x = libm::floorf(x + 0.5) as i16;
        (self.out)(Op::Text { x, row: y + base(size), size, tone, words });
    }

    /// Words from the left, cut to `width`. Returns how wide they are.
    fn text_cut(&mut self, words: &str, x: i16, y: u8, size: u8, tone: u8, width: f32) -> f32 {
        let (kept, more) = cut(self.measure, words, size, width);
        if !more {
            self.text(kept, x as f32, y, size, tone, Align::Left);
            return self.wide(kept, size);
        }
        let mut short = String::<256>::new();
        let _ = short.push_str(kept);
        let _ = short.push_str("...");
        self.text(&short, x as f32, y, size, tone, Align::Left);
        self.wide(&short, size)
    }

    fn numerals(&mut self, words: &str, x: i16, y: u8, h: u8, tone: u8) {
        (self.out)(Op::Numerals { x, y, h, tone, words });
    }

    fn icon(&mut self, glyph: Glyph, x: f32, y: f32, size: u8, tone: u8) {
        (self.out)(Op::Icon { glyph, x: tenths(x), y: tenths(y), size, tone });
    }

    fn bar(&mut self, x: i16, y: u8, w: i16, h: u8, tone: u8) {
        if w > 0 {
            (self.out)(Op::Bar { x, y, w: w as u16, h, tone });
        }
    }

    fn circle(&mut self, x: f32, y: f32, r: f32, w: f32, tone: u8) {
        (self.out)(Op::Circle { x: tenths(x), y: tenths(y), r: tenths(r) as u16, w: tenths(w) as u8, tone });
    }

    fn line(&mut self, points: &[(f32, f32)], w: f32, tone: u8) {
        for pair in points.windows(2) {
            let place = |p: (f32, f32)| (tenths(p.0), tenths(p.1));
            (self.out)(Op::Line { from: place(pair[0]), to: place(pair[1]), w: tenths(w) as u8, tone });
        }
    }

    fn done_mark(&mut self, x: f32, y: f32, tone: u8) {
        self.circle(x, y, 5.5, 2.0, tone);
        self.line(&[(x - 3.0, y), (x - 0.5, y + 2.6), (x + 3.4, y - 2.6)], 2.0, tone);
    }

    fn degree(&mut self, x: i16, y: i16, tone: u8) {
        self.circle(x as f32, y as f32, 2.0, 1.6, tone);
    }
}

fn base(size: u8) -> u8 {
    BASELINE[SIZES.iter().position(|&one| one == size).unwrap_or(1)]
}

/// Lays out one widget. `hot`: it is the page's one urgent thing. `out` is given what to draw
/// and `hits` what the crown can choose, top to bottom.
pub(crate) fn lay(layout: &Layout<'_>, w: &Widget, facts: &Facts<'_>, hot: bool, measure: Measure<'_>, out: &mut dyn FnMut(Op<'_>), hits: &mut dyn FnMut(Hit)) {
    let pen = &mut Pen { out, measure };
    let (x0, y0, wide, high) = (w.x as i16, w.y, w.w as i16, w.h);
    let right = x0 + wide;
    let size = SIZES[w.size.min(2) as usize];
    let line = LINE[w.size.min(2) as usize];
    let tone = if hot { tier::PEAK } else { tone_of(w.tier) };
    // Small words are never quiet: they vanish in daylight.
    let small = tone.max(tier::TEXT);
    let sized = if size == 16 { small } else { tone };
    let side = |all: f32| match w.align {
        Align::Left => x0,
        Align::Center => libm::floorf(x0 as f32 + (wide as f32 - all) / 2.0 + 0.5) as i16,
        Align::Right => libm::floorf(right as f32 - all + 0.5) as i16,
    };
    // Where a caption stands so that its letters are on the numerals' last row.
    let beside = |size: u8| y0 + high - base(size);
    let mut buf = String::<256>::new();
    match w.kind {
        Kind::Clock => {
            // "--:--" until the time is known, as on the built-in dashboard.
            if facts.number(field::TIME).is_some() {
                home::clock_words(facts.now, false, &mut buf);
            } else {
                let _ = buf.push_str("--:--");
            }
            let mut date = String::<16>::new();
            if w.date {
                facts.words(field::DATE, &mut date);
            }
            let ink = numerals_wide(&buf, high);
            let x = side(ink as f32 + if w.date { 10.0 + pen.wide(&date, 19) } else { 0.0 });
            pen.numerals(&buf, x, y0, high, tone);
            pen.text(&date, (x + ink + 10) as f32, beside(19), 19, tier::QUIET, Align::Left);
        }
        Kind::Number => {
            let Some(number) = facts.number(w.field) else { return };
            if holds(w.field) == Some(Holds::Time) {
                home::clock_words(number as u16, false, &mut buf);
            } else {
                let _ = write!(buf, "{}", number);
            }
            let degrees = w.field == field::TEMP;
            let ink = numerals_wide(&buf, high);
            let x = side((ink + if degrees { 7 } else { 0 }) as f32);
            pen.numerals(&buf, x, y0, high, tone);
            if degrees {
                pen.degree(x + ink + 4, y0 as i16 + 3, tone);
            }
        }
        Kind::Countdown => {
            let Some(number) = facts.number(w.field) else { return };
            let far = if number > 10 { facts.number(w.extra) } else { None };
            if let Some(far) = far {
                home::clock_words(far as u16, false, &mut buf);
                pen.numerals(&buf, side(numerals_wide(&buf, high) as f32), y0, high, tone);
            } else {
                let _ = write!(buf, "{}", number);
                let size = if high >= 40 { 19 } else { 16 };
                let ink = numerals_wide(&buf, high);
                let x = side(ink as f32 + 6.0 + pen.wide("min", size));
                pen.numerals(&buf, x, y0, high, tone);
                pen.text("min", (x + ink + 6) as f32, beside(size), size, tone, Align::Left);
            }
        }
        Kind::Text => {
            if !facts.text_of(layout, w, &mut buf) {
                return;
            }
            let pad = if w.icon != 0 { 24 } else { 0 };
            let lines = wrap(pen, &buf, size, (wide - pad) as f32, w, side, |pen, first, x, y| {
                if let Some(glyph) = icon_of(w.icon, facts).filter(|_| first) {
                    pen.icon(glyph, (x - 15) as f32, y as f32 + line as f32 / 2.0, size - 1, sized);
                }
            }, sized);
            if let Some(act) = opens(w.press) {
                hits(Hit { top: y0 - 2, bottom: y0 + lines * line + 2, act });
            }
        }
        Kind::Focus => {
            if !facts.linked() {
                return;
            }
            let Some(event) = facts.next else {
                pen.text(if facts.any_event { "Nothing more today" } else { "No events today" }, x0 as f32, y0 + 4, 22, tone, Align::Left);
                return;
            };
            let wait = facts.wait().unwrap_or(0);
            let mut time = String::<8>::new();
            home::clock_words(event.start, false, &mut time);
            let mut detail = String::<32>::new();
            let mut x = x0;
            if facts.soon() {
                let _ = write!(buf, "{}", wait);
                let ink = numerals_wide(&buf, 44);
                pen.numerals(&buf, x, y0 + 2, 44, tone);
                pen.text("min", (x + ink + 6) as f32, y0 + 46 - base(19), 19, tone, Align::Left);
                x += ink + 48;
                let _ = detail.push_str(&time);
            } else {
                if w.words {
                    let _ = write!(detail, "{}, ", time);
                } else {
                    pen.numerals(&time, x, y0 + 8, 34, tone);
                    x += numerals_wide(&time, 34) + 16;
                }
                let _ = detail.push_str("in ");
                span(wait, &mut detail);
            }
            buf.clear();
            fold(event.title, &mut buf);
            pen.text_cut(&buf, x, y0, 22, tone, (right - x) as f32);
            pen.text_cut(&detail, x, y0 + 30, 16, small, (right - x) as f32);
        }
        Kind::Weather => {
            let Some(glyph) = facts.glyph.filter(|_| !facts.degrees.is_empty()) else { return };
            let ink = numerals_wide(&facts.degrees, 16) + 7;
            let core = 26 + ink;
            let words = pen.wide(&facts.sky, 16);
            let full = w.words && !facts.sky.is_empty() && core as f32 + 8.0 + words <= wide as f32;
            let x = side(core as f32 + if full { 8.0 + words } else { 0.0 });
            pen.icon(glyph, (x + 11) as f32, (y0 + 12) as f32, 22, tone);
            pen.numerals(&facts.degrees, x + 26, y0 + 4, 16, tone);
            pen.degree(x + 26 + ink - 4, y0 as i16 + 6, tone);
            if full {
                pen.text(&facts.sky, (x + core + 8) as f32, y0 + 5, 16, small, Align::Left);
            }
        }
        Kind::List => list(pen, w, facts, hot, line, size, hits),
        Kind::Note => {
            let Some((at, notice, age)) = notices(facts, w).next() else {
                pen.text(if facts.board.notices().is_empty() { "No notifications" } else { "Nothing new" }, x0 as f32, y0 + 12, 22, tone, Align::Left);
                return;
            };
            let age = ago(age);
            let mut under = String::<160>::new();
            if w.show_text {
                who(notice, &mut buf);
                fold(&notice.body, &mut under);
            } else {
                fold(&notice.from, &mut buf);
                fold(&notice.app, &mut under);
                if !under.is_empty() {
                    let _ = under.push_str(", ");
                }
                let _ = under.push_str(&age);
            }
            let top = if w.show_text { pen.wide(&age, 16) + 10.0 } else { 0.0 };
            pen.text_cut(&buf, x0, y0, 22, tone, wide as f32 - top);
            if w.show_text {
                pen.text(&age, right as f32, y0 + base(22) - base(16), 16, small, Align::Right);
            }
            pen.text_cut(&under, x0, y0 + 30, 16, small, wide as f32);
            if w.press == Press::Item {
                hits(Hit { top: y0 - 2, bottom: y0 + 54, act: Act::Notice(at) });
            }
        }
        Kind::Notes => {
            let mut any = false;
            let mut y = y0;
            for (row, (at, notice, age)) in notices(facts, w).filter(|(at, ..)| !w.skip_next || *at > 0).take(w.rows as usize).enumerate() {
                any = true;
                let age = ago(age);
                let middle = y as f32 + line as f32 / 2.0;
                // A filled mark while it is new, an open one once the list has been opened.
                if (at as usize) < facts.board.unread() {
                    pen.circle((x0 + 8) as f32, middle, 4.5, 0.0, sized);
                } else {
                    pen.circle((x0 + 8) as f32, middle, 4.0, 2.0, sized);
                }
                pen.text(&age, right as f32, y + base(size) - base(16), 16, tier::TEXT, Align::Right);
                buf.clear();
                who(notice, &mut buf);
                let room = (wide - 24) as f32 - pen.wide(&age, 16) - 10.0;
                pen.text_cut(&buf, x0 + 24, y, size, sized, room);
                let top = y;
                y += line;
                if row == 0 && w.show_text {
                    buf.clear();
                    fold(&notice.body, &mut buf);
                    pen.text_cut(&buf, x0 + 24, y, 16, small, (wide - 24) as f32);
                    y += line;
                }
                if w.press == Press::Item {
                    hits(Hit { top: top - 1, bottom: y + 1, act: Act::Notice(at) });
                }
            }
            if !any {
                let words = match (facts.board.notices().is_empty(), w.extra) {
                    (true, _) => "No notifications",
                    (false, 0) => "Nothing earlier",
                    _ => "Nothing new",
                };
                pen.text(words, x0 as f32, y0, size, sized, Align::Left);
            }
        }
        Kind::Music => {
            if !facts.linked() {
                return;
            }
            if !facts.has_music() {
                pen.text("Nothing playing", x0 as f32, y0, size, sized, Align::Left);
                return;
            }
            let song = crate::playing();
            // The sign says what it does now: a triangle while it plays, two bars while it is
            // paused.
            let middle = y0 + line / 2;
            if song.playing {
                let (left, y) = (x0 as f32 + 4.0, middle as f32);
                pen.line(&[(left, y - 5.0), (left + 9.0, y), (left, y + 5.0), (left, y - 5.0)], 2.0, sized);
            } else {
                pen.bar(x0 + 4, middle - 6, 3, 12, sized);
                pen.bar(x0 + 10, middle - 6, 3, 12, sized);
            }
            let one = w.rows == 1;
            // Where small words go: beside the title on its own row, or on the line under it.
            let last = if one { y0 + base(size) - base(16) } else { y0 + line };
            let mut room = (wide - 24) as f32;
            let app = pen.wide(&song.player, 16);
            // Left out where it would take too much from the rest.
            if w.player && app > 0.0 && app <= wide as f32 / 3.0 {
                pen.text(&song.player, right as f32, last, 16, tier::TEXT, Align::Right);
                room -= app + 10.0;
            }
            let _ = buf.push_str(song.name());
            if one && !song.artist.is_empty() {
                let _ = buf.push_str(" - ");
                let _ = buf.push_str(&song.artist);
            }
            pen.text_cut(&buf, x0 + 24, y0, size, sized, if one { room } else { (wide - 24) as f32 });
            if !one {
                buf.clear();
                let _ = buf.push_str(&song.artist);
                pen.text_cut(&buf, x0 + 24, last, 16, small, room);
            }
            if w.press == Press::Item {
                hits(Hit { top: y0 - 2, bottom: y0 + high + 2, act: Act::Music });
            }
        }
        Kind::Data => {
            let card = facts.board.data_card(w.field.wrapping_sub(field::DATA_1) as usize);
            let (mut label, mut old) = (String::<16>::new(), false);
            match card.filter(|card| !card.label.is_empty()) {
                Some(card) => {
                    fold(card.label, &mut label);
                    fold(if card.value.is_empty() { "No value yet" } else { card.value }, &mut buf);
                    old = card.old && !card.value.is_empty();
                }
                None => {
                    let _ = write!(label, "Data card {}", w.field.wrapping_sub(field::DATA_1) + 1);
                    let _ = buf.push_str(if card.is_some() { "Set up in Lens" } else { "Waiting for Lens" });
                }
            }
            pen.text_cut(&label, x0, y0, 16, small, (wide - if old { 18 } else { 0 }) as f32);
            if old {
                // The small clock of what may no longer be true.
                let (x, y) = ((right - 6) as f32, (y0 + 10) as f32);
                pen.circle(x, y, 5.0, 1.6, tier::TEXT);
                pen.line(&[(x, y - 3.0), (x, y), (x + 2.4, y)], 1.4, tier::TEXT);
            }
            pen.text_cut(&buf, x0, y0 + 20, size, sized, wide as f32);
        }
        Kind::Live => {
            for (at, going) in facts.going(w.field == field::LIVE_ALL).iter().take(w.rows as usize).enumerate() {
                let y = y0 + at as u8 * 20;
                let tone = if hot && going.icon == Glyph::Spark { tier::PEAK } else { tone_of(w.tier).max(tier::TEXT) };
                pen.icon(going.icon, (x0 + 8) as f32, (y + 10) as f32, 16, tone);
                pen.text_cut(&going.words, x0 + 22, y, 16, tone, (wide - 22) as f32);
                if w.press == Press::Item {
                    hits(Hit { top: y - 1, bottom: y + 21, act: going.act });
                }
            }
        }
        Kind::DayLine => day_line(pen, facts, x0, y0, wide, tone_of(w.tier)),
        Kind::Rain => {
            let Some(rain) = &facts.rain else { return };
            let step = wide / 12;
            for (at, &bar) in rain.bars.iter().enumerate() {
                let tall = if bar > 0 { libm::floorf((high - 4) as f32 * bar as f32 / 9.0 + 0.5).max(3.0) as u8 } else { 2 };
                pen.bar(x0 + at as i16 * step, y0 + high - tall, step - 4, tall, if bar > 0 { tone } else { tier::TRACE });
            }
        }
        Kind::Bar => {
            let Some(part) = part(facts, w) else { return };
            pen.bar(x0, y0 + 3, wide, 2, tier::TRACE);
            pen.bar(x0, y0 + 2, libm::floorf(wide as f32 * part + 0.5) as i16, 4, tone);
        }
        Kind::Ring => {
            let Some(part) = part(facts, w) else { return };
            let half = wide as f32 / 2.0;
            let (x, y, r) = (x0 as f32 + half, y0 as f32 + half, half - 2.0);
            pen.circle(x, y, r, 2.0, tier::TRACE);
            if part >= 1.0 {
                pen.circle(x, y, r, 3.0, tone);
            } else if part > 0.0 {
                (pen.out)(Op::Arc { x: tenths(x), y: tenths(y), r: tenths(r) as u16, from: -90, sweep: (360.0 * part) as u16, w: 30, tone });
            }
            if wide >= 44 {
                let _ = write!(buf, "{}", facts.number(w.field).unwrap_or(0));
                pen.text(&buf, x, y0 + libm::floorf(half + 0.5) as u8 - 11, 19, small, Align::Center);
            }
        }
        Kind::Line => pen.bar(x0, y0, wide, 2, tone),
        Kind::Icon => {
            if let Some(glyph) = icon_of(w.icon, facts) {
                pen.icon(glyph, x0 as f32 + wide as f32 / 2.0, y0 as f32 + high as f32 / 2.0, wide as u8 - 2, tone);
            }
        }
        Kind::Turn => turn(pen, facts, x0, y0, right, tone),
    }
}

fn icon_of(icon: u8, facts: &Facts<'_>) -> Option<Glyph> {
    if icon == io_local_layout::ICON_SKY { facts.glyph } else { Glyph::ALL.get((icon as usize).wrapping_sub(1)).copied() }
}

/// What a press on a text widget opens.
fn opens(press: Press) -> Option<Act> {
    Some(match press {
        Press::Agents => Act::Agents,
        Press::Cards => Act::Cards,
        Press::Reminders => Act::Todos,
        Press::Agenda => Act::Agenda,
        Press::Navigation => Act::Route,
        Press::Notifications => Act::Notices,
        Press::None | Press::Tick | Press::Item => return None,
    })
}

/// How much of `max` a bar or a ring's number is, 0 to 1.
fn part(facts: &Facts<'_>, w: &Widget) -> Option<f32> {
    Some((facts.number(w.field)?.max(0) as f32 / w.extra.max(1) as f32).min(1.0))
}

fn who(notice: &Notice, out: &mut String<256>) {
    if !notice.app.is_empty() {
        fold(&notice.app, out);
        let _ = out.push_str(" - ");
    }
    fold(&notice.from, out);
}

/// The notifications a widget is about: its place in the list, itself, and its age.
fn notices<'f>(facts: &'f Facts<'_>, w: &Widget) -> impl Iterator<Item = (u8, &'f Notice, u16)> {
    let (now, within) = (facts.now, w.extra as u16);
    facts.board.notices().iter().enumerate().map(move |(at, notice)| (at as u8, notice, notice.age_min(now))).filter(move |(_, _, age)| within == 0 || *age <= within)
}

/// Breaks `words` between words into the widget's lines; what does not fit the last ends in
/// "...". `lead` is told where each line begins. Returns how many lines there are.
#[allow(clippy::too_many_arguments)]
fn wrap(pen: &mut Pen<'_, '_>, words: &str, size: u8, width: f32, w: &Widget, side: impl Fn(f32) -> i16, lead: impl Fn(&mut Pen<'_, '_>, bool, i16, u8), tone: u8) -> u8 {
    let line = LINE[w.size.min(2) as usize];
    let pad = if w.icon != 0 { 24 } else { 0 };
    let (mut rest, mut lines) = (words.trim(), 0u8);
    while !rest.is_empty() && lines < w.rows {
        let mut end = rest.len();
        let last = lines + 1 == w.rows;
        if !last {
            // As many whole words as fit, and one at least.
            let (mut wide, mut fits) = (0.0, None);
            for (at, letter) in rest.char_indices() {
                if letter == ' ' && (wide <= width || fits.is_none()) {
                    fits = Some(at);
                }
                wide += pen.wide(&rest[at..at + 1], size);
            }
            if wide > width {
                end = fits.unwrap_or(rest.len());
            }
        }
        let y = w.y + lines * line;
        let (kept, more) = if end == rest.len() { cut(pen.measure, rest, size, width) } else { (&rest[..end], false) };
        let mut short = String::<256>::new();
        let shown = if more {
            let _ = short.push_str(kept);
            let _ = short.push_str("...");
            short.as_str()
        } else {
            kept
        };
        let x = if w.align == Align::Left { w.x as i16 + pad } else { side(pen.wide(shown, size) + pad as f32) + pad };
        pen.text(shown, x as f32, y, size, tone, Align::Left);
        lead(pen, lines == 0, x, y);
        rest = rest[end..].trim_start();
        lines += 1;
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn list(pen: &mut Pen<'_, '_>, w: &Widget, facts: &Facts<'_>, hot: bool, line: u8, size: u8, hits: &mut dyn FnMut(Hit)) {
    let (x0, y0, wide) = (w.x as i16, w.y, w.w as i16);
    let right = x0 + wide;
    let tone = if hot { tier::PEAK } else { tone_of(w.tier) };
    let plain = if size == 16 { tone_of(w.tier).max(tier::TEXT) } else { tone_of(w.tier) };
    let (rows, count) = facts.rows(w);
    if rows.is_empty() {
        if !facts.linked() {
            return;
        }
        match w.field {
            field::AGENDA => pen.text("Nothing more today", x0 as f32, y0, size, tone, Align::Left),
            field::AGENTS => pen.text("No agents running", x0 as f32, y0, size, tone, Align::Left),
            // Today with an event ahead that the list leaves out is not done.
            field::TODAY if facts.next.is_some() => {}
            _ => {
                pen.done_mark((x0 + 8) as f32, y0 as f32 + line as f32 / 2.0, tone);
                pen.text("All done", (x0 + 24) as f32, y0, size, tone, Align::Left);
            }
        }
        return;
    }
    let times = w.extra == 1;
    let pad = if times { 82 } else { 24 };
    let more = count - rows.len();
    for (at, Row { mark, title, due, at: time, late, act }) in rows.iter().enumerate() {
        let y = y0 + at as u8 * line;
        let (x, middle) = ((x0 + pad - 16) as f32, y as f32 + line as f32 / 2.0);
        let done = *mark == Mark::Done;
        let tone = match (done, *late && hot) {
            (true, _) => tier::QUIET,
            (_, true) => tier::PEAK,
            _ => plain,
        };
        if times {
            pen.text(time, (x0 + 48) as f32, y, size, tone, Align::Right);
        }
        match mark {
            Mark::Event => pen.circle(x, middle, 4.5, 0.0, tone),
            Mark::Reminder => pen.icon(Glyph::Bell, x, middle, 17, tone),
            Mark::Todo => pen.circle(x, middle, 5.5, 2.0, tone),
            Mark::Done | Mark::AgentDone => pen.done_mark(x, middle, tone),
            Mark::AgentWaits => pen.icon(Glyph::Spark, x, middle, 17, tone),
            Mark::Agent => {
                pen.circle(x, middle, 5.5, 2.0, tone);
                pen.circle(x, middle, 1.8, 0.0, tone);
            }
        }
        let mut words = String::<16>::new();
        let last = at + 1 == w.rows as usize && more > 0;
        if last {
            let _ = write!(words, "+{} more", more);
        } else {
            let _ = words.push_str(due);
        }
        let taken = if words.is_empty() { 0.0 } else { pen.wide(&words, 16) + 10.0 };
        pen.text(&words, right as f32, y + base(size) - base(16), 16, if *late && hot && !last { tier::PEAK } else { tier::TEXT }, Align::Right);
        let long = libm::floorf(pen.text_cut(title, x0 + pad, y, size, tone, (wide - pad) as f32 - taken) + 0.5) as i16;
        if *late && *mark != Mark::AgentWaits && !done {
            pen.bar(x0 + pad, y + line - 2, long, 2, tone);
        }
        if done {
            pen.bar(x0 + pad - 2, y + base(size) - 6, long + 4, 2, tier::QUIET);
        }
        let act = match w.press {
            Press::Tick if matches!(act, Act::Tick(_)) => *act,
            Press::Item => *act,
            _ => continue,
        };
        hits(Hit { top: y - 1, bottom: y + line + 1, act });
    }
}

/// The day from 7 to 21, with its events and where now is.
fn day_line(pen: &mut Pen<'_, '_>, facts: &Facts<'_>, x0: i16, y0: u8, wide: i16, tone: u8) {
    if !facts.linked() {
        return;
    }
    let right = x0 + wide;
    let at = |minute: u16| x0 + libm::floorf((wide - 1) as f32 * ((minute as f32 - 420.0) / 840.0).clamp(0.0, 1.0) + 0.5) as i16;
    let (y, now) = (y0 + 13, at(facts.now));
    if now > x0 + 8 {
        pen.bar(x0, y, now - 5 - x0, 2, tier::TRACE);
    }
    if now < right - 8 {
        pen.bar(now + 5, y, right - now - 5, 2, tier::QUIET);
    }
    for hour in (9..21u16).step_by(3) {
        let x = at(hour * 60);
        pen.bar(x - 1, y + 5, 2, 4, if hour * 60 > facts.now { tier::QUIET } else { tier::TRACE });
        let mut words = String::<4>::new();
        let _ = write!(words, "{}", (hour + 11) % 12 + 1);
        pen.text(&words, x as f32, y0 + 23, 16, tier::TEXT, Align::Center);
    }
    for event in home::events(facts.board) {
        let (from, to) = (at(event.start), at(event.end));
        pen.bar(from + 1, y - 7, to - from - 2, 4, if event.end <= facts.now { tier::TRACE } else { tone });
    }
    pen.bar((now - 1).max(x0), y0 + 1, 3, 21, tier::TEXT);
}

/// The next turn: its arrow, how far it is and the road.
fn turn(pen: &mut Pen<'_, '_>, facts: &Facts<'_>, x0: i16, y0: u8, right: i16, tone: u8) {
    if facts.board.nav().is_empty() {
        return;
    }
    let mut parts = facts.board.nav().split('\u{1f}');
    let (mut distance, mut road) = (String::<32>::new(), String::<96>::new());
    fold(parts.next().unwrap_or(""), &mut distance);
    fold(parts.next().unwrap_or(""), &mut road);
    let way = parts.nth(3).unwrap_or("");
    let (x, y) = ((x0 + 30) as f32, y0 as f32);
    match way {
        "left" | "right" => {
            let d = if way == "right" { 1.0 } else { -1.0 };
            pen.line(&[(x - d * 14.0, y + 80.0), (x - d * 14.0, y + 32.0), (x - d * 6.0, y + 24.0), (x + d * 22.0, y + 24.0)], 4.0, tone);
            pen.line(&[(x + d * 10.0, y + 11.0), (x + d * 23.0, y + 24.0), (x + d * 10.0, y + 37.0)], 4.0, tone);
        }
        "uturn" => {
            pen.line(&[(x + 14.0, y + 80.0), (x + 14.0, y + 20.0), (x + 6.0, y + 12.0), (x - 6.0, y + 12.0), (x - 14.0, y + 20.0), (x - 14.0, y + 58.0)], 4.0, tone);
            pen.line(&[(x - 25.0, y + 46.0), (x - 14.0, y + 59.0), (x - 3.0, y + 46.0)], 4.0, tone);
        }
        "arrive" => {
            pen.circle(x, y + 44.0, 24.0, 4.0, tone);
            pen.circle(x, y + 44.0, 8.0, 0.0, tone);
        }
        "roundabout" => {
            pen.circle(x, y + 54.0, 18.0, 4.0, tone);
            pen.line(&[(x, y + 36.0), (x, y + 10.0)], 4.0, tone);
            pen.line(&[(x - 12.0, y + 22.0), (x, y + 10.0), (x + 12.0, y + 22.0)], 4.0, tone);
        }
        _ => {
            pen.line(&[(x, y + 80.0), (x, y + 10.0)], 4.0, tone);
            pen.line(&[(x - 14.0, y + 24.0), (x, y + 10.0), (x + 14.0, y + 24.0)], 4.0, tone);
        }
    }
    let x = x0 + 72;
    let digits = distance.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && !distance[digits..].starts_with('.') {
        let (number, unit) = distance.split_at(digits);
        pen.numerals(number, x, y0 + 6, 44, tone);
        pen.text(unit.trim_start(), (x + numerals_wide(number, 44) + 6) as f32, y0 + 50 - base(19), 19, tone, Align::Left);
    } else {
        pen.text(&distance, x as f32, y0 + 24, 22, tone, Align::Left);
    }
    let size = if pen.wide(&road, 22) <= (right - x) as f32 { 22 } else { 19 };
    pen.text_cut(&road, x, y0 + 79 - base(size), size, tone, (right - x) as f32);
}
