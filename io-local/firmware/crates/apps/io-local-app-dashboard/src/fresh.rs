//! How old what the phone said is, and the small mark beside what may no longer be true.
//!
//! The phone sends only what has changed, so silence means either that nothing did or that the
//! phone could not ask. Lens therefore says now and then how old each part is by its own
//! knowledge ([`FIELD_FRESH`]); from the first time it does, only that counts. From an older
//! Lens the time each part last arrived is used. The glasses go on counting by their own clock,
//! so the mark comes by itself when the phone falls silent.

use heapless::String;
use io_local_layout::{Kind, Layout, Piece, field};
use io_local_ui::stroke::tier;
use io_local_ui::{RenderBackend, StateHasher, StereoPainter};

use crate::board;
use crate::board::*;

/// The parts that have an age, in the order [`FIELD_FRESH`] names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Weather,
    Calendar,
    /// The to-dos and the next reminder.
    Todos,
    Agents,
    PhoneBattery,
}

pub const ABOUTS: usize = 5;

impl About {
    pub const ALL: [Self; ABOUTS] = [Self::Weather, Self::Calendar, Self::Todos, Self::Agents, Self::PhoneBattery];

    /// Minutes for which each holds good. Lens says how old they are every five minutes at most.
    pub const fn limit_min(self) -> u32 {
        match self {
            Self::Weather => 90,
            Self::Calendar | Self::Todos | Self::PhoneBattery => 60,
            Self::Agents => 12,
        }
    }

    /// The part that a field of the dashboard belongs to.
    const fn of(field: u8) -> Option<Self> {
        Some(match field {
            FIELD_WEATHER | FIELD_RAIN => Self::Weather,
            FIELD_AGENDA | FIELD_NEXT_EVENT => Self::Calendar,
            FIELD_TODO | FIELD_NEXT_REMINDER => Self::Todos,
            FIELD_AGENT | FIELD_AGENTS => Self::Agents,
            _ => return None,
        })
    }
}

/// The parts a made dashboard shows anything of, a bit for each.
pub(crate) fn parts(layout: &Layout<'_>) -> u8 {
    let of_field = |id: u8| match id {
        field::NEXT_TITLE..=field::EVENTS_LEFT | field::TODAY | field::AGENDA => Some(About::Calendar),
        field::TODOS_COUNT..=field::REMINDER_LATE | field::TODOS => Some(About::Todos),
        field::TEMP..=field::RAIN_IN_MIN => Some(About::Weather),
        field::AGENTS_WAITING..=field::AGENT_WHAT | field::AGENTS | field::LIVE_AGENTS => Some(About::Agents),
        field::PHONE_BATTERY => Some(About::PhoneBattery),
        _ => None,
    };
    let of_kind = |kind: Kind| match kind {
        Kind::DayLine | Kind::Focus => Some(About::Calendar),
        Kind::Rain | Kind::Weather => Some(About::Weather),
        _ => None,
    };
    let mut all = 0;
    for widget in (0..layout.widgets() as u8).filter_map(|index| layout.widget(index)) {
        let words = widget.text.into_iter().flat_map(|text| layout.pieces(text)).map(|piece| match piece {
            Piece::Field(id) => of_field(id),
            _ => None,
        });
        for about in [of_kind(widget.kind), of_field(widget.field)].into_iter().chain(words).flatten() {
            all |= 1 << about as u8;
        }
    }
    all
}

/// Whether any of `parts` is old.
pub(crate) fn any_old(parts: u8) -> bool {
    About::ALL.into_iter().any(|about| parts & 1 << about as u8 != 0 && board().old(about).is_some())
}

/// When each part was last known to be true, by the glasses' clock.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ages {
    at_ms: [u32; ABOUTS],
    /// A bit for each part something is known about.
    known: u8,
    /// The phone says itself how old things are.
    told: bool,
}

impl Ages {
    pub const fn new() -> Self {
        Self { at_ms: [0; ABOUTS], known: 0, told: false }
    }

    /// A field came.
    pub fn arrived(&mut self, field: u8, now_ms: u32) {
        if let Some(about) = About::of(field).filter(|_| !self.told) {
            self.set(about, now_ms);
        }
    }

    /// The phone said how many minutes old each part is, `-` for one it says nothing about.
    pub fn take(&mut self, text: &str, now_ms: u32) {
        for (about, age) in About::ALL.into_iter().zip(text.split(' ')) {
            if let Ok(minutes) = age.parse::<u16>() {
                self.told = true;
                self.set(about, now_ms.wrapping_sub(minutes as u32 * 60_000));
            }
        }
    }

    /// When a part was last known to be true, if anything is known of it.
    pub fn at_ms(&self, about: About) -> Option<u32> {
        (self.known & 1 << about as u8 != 0).then_some(self.at_ms[about as usize])
    }

    pub fn set(&mut self, about: About, at_ms: u32) {
        self.at_ms[about as usize] = at_ms;
        self.known |= 1 << about as u8;
    }

    /// How many minutes old a part is, once that is past what it holds good for.
    pub fn old(&self, about: About, now_ms: u32) -> Option<u32> {
        let age = now_ms.wrapping_sub(self.at_ms[about as usize]) / 60_000;
        (self.known & 1 << about as u8 != 0 && age >= about.limit_min()).then_some(age)
    }
}

/// The age as a page's top line says it: tens of minutes, then hours, then days.
fn rounded(minutes: u32) -> (u32, &'static str) {
    match minutes {
        0..60 => (minutes / 10 * 10, "min"),
        60..2880 => (minutes / 60, "h"),
        _ => (minutes / 1440, "days"),
    }
}

/// " - 2 h old" at the end of a page's top line, if what the page shows is old.
pub(crate) fn add_words<const N: usize>(about: About, out: &mut String<N>) {
    use core::fmt::Write;
    if let Some(minutes) = board().old(about) {
        let (count, unit) = rounded(minutes);
        let mut words = String::<24>::new();
        let _ = write!(words, " - {} {} old", count, unit);
        let _ = out.push_str(&words);
    }
}

/// What the ages change on the pages that say them in words.
pub(crate) fn mark(hasher: &mut StateHasher) {
    for about in About::ALL {
        if let Some(minutes) = board().old(about) {
            let (count, unit) = rounded(minutes);
            hasher.write_u8(about as u8);
            hasher.write_u32(count);
            hasher.write_u8(unit.len() as u8);
        }
    }
}

/// How much of a line the mark takes, with the gap before it.
pub(crate) const MARK_W: f32 = 18.0;

/// The mark: a small dim clock face, its middle [`MARK_W`] less its radius from `x`.
pub(crate) fn draw_mark<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, x: f32, y: f32) {
    let x = x + MARK_W - 6.0;
    painter.stroke_circle(x, y, 5.0, 1.6, tier::QUIET, 255);
    painter.stroke_polyline(&[(x, y - 3.0), (x, y), (x + 2.4, y)], 1.4, false, tier::QUIET, 255);
}
