#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
//! Dashboards a person made: the bytes of one, checked and read (`creator/FORMAT.md`).
//!
//! `creator/layout.mjs` is the reference: [`check`] takes exactly what its `unpack` takes and
//! refuses what it refuses. A test runs both over the same thousands of damaged layouts.
//!
//! Nothing is unpacked into tables. [`check`] goes over the bytes once; a [`Layout`] then reads
//! each widget, condition and text out of them when it is asked for, so one stored dashboard
//! takes its own bytes in memory and no more. Every read has bounds, checked or not: bytes that
//! were never checked give wrong pictures, not a panic.

pub mod link;

/// The version of the format this reads, and every one before it.
pub const VERSION: u8 = 3;
pub const MAX_BYTES: usize = 1984;
pub const MAX_WIDGETS: usize = 48;
pub const MAX_PAGE_WIDGETS: usize = 32;
pub const MAX_CONDITIONS: usize = 16;
pub const MAX_STRINGS: usize = 48;
pub const MAX_STRING: usize = 64;
pub const NAME: usize = 20;
const HEAD: usize = 32;

/// Where a widget may be: left, top, right, bottom.
pub const SAFE: (u16, u16, u16, u16) = (56, 12, 484, 212);
/// The place of the microphone, battery and link signs. No widget may touch it.
pub const CORNER: (u16, u16, u16, u16) = (406, 12, 484, 44);

/// The height of a line of text, and where its letters stand in it, for sizes 16, 19 and 22.
pub const LINE: [u8; 3] = [20, 24, 28];
pub const BASELINE: [u8; 3] = [15, 18, 21];
pub const SIZES: [u8; 3] = [16, 19, 22];

/// The fields that are read by number elsewhere.
pub mod field {
    pub const TIME: u8 = 1;
    pub const DATE: u8 = 2;
    pub const WEEKDAY: u8 = 3;
    pub const NEXT_TITLE: u8 = 10;
    pub const NEXT_START: u8 = 11;
    pub const NEXT_IN_MIN: u8 = 12;
    pub const NEXT_IN: u8 = 13;
    pub const NEXT_DUE: u8 = 14;
    pub const NEXT_LEAVE: u8 = 15;
    pub const THEN_TITLE: u8 = 16;
    pub const THEN_START: u8 = 17;
    pub const EVENTS_LEFT: u8 = 18;
    pub const TODOS_COUNT: u8 = 20;
    pub const TODOS_LINE: u8 = 21;
    pub const REMINDER: u8 = 22;
    pub const REMINDER_LATE: u8 = 23;
    pub const TEMP: u8 = 30;
    pub const SKY: u8 = 31;
    pub const SKY_ICON: u8 = 32;
    pub const RAIN_IN_MIN: u8 = 33;
    pub const SUNSET: u8 = 34;
    pub const PLACE: u8 = 35;
    pub const AGENTS_WAITING: u8 = 40;
    pub const AGENTS_LINE: u8 = 41;
    pub const AGENT_NEEDS: u8 = 42;
    pub const AGENT_WHAT: u8 = 43;
    pub const BATTERY: u8 = 50;
    pub const PHONE_BATTERY: u8 = 51;
    pub const LINKED: u8 = 52;
    pub const CARD: u8 = 60;
    pub const NAV_DISTANCE: u8 = 70;
    pub const NAV_ROAD: u8 = 71;
    pub const NAV_TRIP: u8 = 72;
    pub const TIMER_IN_MIN: u8 = 80;
    pub const TIMER_NAME: u8 = 81;
    pub const NOTIFICATIONS_COUNT: u8 = 90;
    pub const NOTIFICATIONS_NEW: u8 = 91;
    pub const NOTIFICATIONS_LINE: u8 = 92;
    pub const NOTIFICATION_APP: u8 = 93;
    pub const NOTIFICATION_FROM: u8 = 94;
    pub const NOTIFICATION_AGE: u8 = 95;
    pub const NOTIFICATION_AGE_MIN: u8 = 96;
    pub const TODAY: u8 = 100;
    pub const AGENDA: u8 = 101;
    pub const TODOS: u8 = 102;
    pub const AGENTS: u8 = 103;
    pub const LIVE_ALL: u8 = 110;
    pub const LIVE_AGENTS: u8 = 111;
    pub const MUSIC_TITLE: u8 = 120;
    pub const MUSIC_ARTIST: u8 = 121;
    pub const MUSIC_STATE: u8 = 122;
    pub const MUSIC_APP: u8 = 123;
    pub const MUSIC_PLAYING: u8 = 124;
    pub const MUSIC_ALBUM: u8 = 125;
    pub const DATA_1: u8 = 130;
    pub const DATA_3: u8 = 132;
}

/// What a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Text,
    Number,
    /// Minutes after midnight.
    Time,
    Flag,
    Icon,
    List,
    Live,
    /// A label and a value the phone fetched.
    Data,
}

/// What a field holds, or `None` where there is no such field.
pub const fn holds(id: u8) -> Option<Holds> {
    Some(match id {
        1 | 11 | 15 | 17 | 34 => Holds::Time,
        12 | 18 | 20 | 30 | 33 | 40 | 50 | 51 | 80 | 90 | 91 | 96 => Holds::Number,
        2 | 3 | 10 | 13 | 14 | 16 | 21 | 22 | 31 | 35 | 41..=43 | 60 | 70..=72 | 81 | 92..=95 | 120..=123 | 125 => Holds::Text,
        23 | 52 | 124 => Holds::Flag,
        32 => Holds::Icon,
        100..=103 => Holds::List,
        110 | 111 => Holds::Live,
        130..=132 => Holds::Data,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Text = 1,
    Clock,
    Number,
    Countdown,
    Icon,
    Line,
    Bar,
    Ring,
    List,
    Live,
    DayLine,
    Rain,
    Turn,
    Focus,
    Weather,
    Notes,
    Note,
    Music,
    Data,
}

const KINDS: [Kind; 19] = [
    Kind::Text, Kind::Clock, Kind::Number, Kind::Countdown, Kind::Icon, Kind::Line, Kind::Bar, Kind::Ring, Kind::List,
    Kind::Live, Kind::DayLine, Kind::Rain, Kind::Turn, Kind::Focus, Kind::Weather, Kind::Notes, Kind::Note,
    Kind::Music, Kind::Data,
];

/// What a kind of widget can have. The heights are `HEIGHTS`'.
mod has {
    pub const SIZE: u16 = 1;
    pub const ALIGN: u16 = 2;
    pub const TEXT: u16 = 4;
    pub const FIELD: u16 = 8;
    pub const PRESS: u16 = 16;
    pub const ICON: u16 = 32;
    pub const DATE: u16 = 64;
    pub const WORDS: u16 = 128;
    pub const SKIP: u16 = 256;
    pub const SHOW: u16 = 512;
    pub const ROWS: u16 = 1024;
    pub const PLAYER: u16 = 2048;
}

impl Kind {
    pub const fn from_id(id: u8) -> Option<Self> {
        if id >= 1 && id <= 19 { Some(KINDS[id as usize - 1]) } else { None }
    }

    const fn has(self) -> u16 {
        use has::*;
        match self {
            Self::Text => SIZE | ALIGN | TEXT | PRESS | ICON | ROWS,
            Self::Clock => ALIGN | DATE,
            Self::Number | Self::Countdown => ALIGN | FIELD,
            Self::Icon => ICON,
            Self::Line | Self::DayLine | Self::Rain | Self::Turn => 0,
            Self::Bar | Self::Ring => FIELD,
            Self::List => SIZE | FIELD | PRESS | SKIP | ROWS,
            Self::Live => FIELD | PRESS | ROWS,
            Self::Focus => WORDS,
            Self::Weather => ALIGN | WORDS,
            Self::Notes => SIZE | PRESS | SKIP | SHOW | ROWS,
            Self::Note => PRESS | SHOW,
            Self::Music => SIZE | PRESS | PLAYER | ROWS,
            Self::Data => SIZE | FIELD,
        }
    }

    /// The least width, and the most rows.
    const fn least(self) -> (u16, u8) {
        match self {
            Self::Text => (24, 8),
            Self::Clock | Self::Number | Self::Countdown | Self::Bar => (40, 0),
            Self::Icon | Self::Line => (16, 0),
            Self::Ring => (32, 0),
            Self::List => (120, 8),
            Self::Live => (90, 3),
            Self::DayLine | Self::Turn => (200, 0),
            Self::Rain | Self::Data => (96, 0),
            Self::Focus | Self::Note => (160, 0),
            Self::Weather => (64, 0),
            Self::Notes => (160, 5),
            Self::Music => (160, 2),
        }
    }
}

/// How bright a thing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Tier {
    Trace,
    Quiet,
    Text,
    Peak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Press {
    None,
    Tick,
    Item,
    Agents,
    Cards,
    Reminders,
    Agenda,
    Navigation,
    Notifications,
}

const PRESSES: [Press; 9] = [
    Press::None, Press::Tick, Press::Item, Press::Agents, Press::Cards, Press::Reminders, Press::Agenda, Press::Navigation,
    Press::Notifications,
];

/// The icon's number that means the sky, whatever it is.
pub const ICON_SKY: u8 = 64;

/// One widget, as its 16 bytes say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Widget {
    pub kind: Kind,
    /// Which of [`SIZES`].
    pub size: u8,
    pub tier: Tier,
    pub align: Align,
    pub x: u16,
    pub y: u8,
    pub w: u16,
    pub h: u8,
    pub text: Option<u8>,
    /// The field it shows, or the list it is from; 0 for none.
    pub field: u8,
    pub when: Option<u8>,
    pub press: Press,
    /// 0 for none, 1 to 17 an icon, or [`ICON_SKY`].
    pub icon: u8,
    pub date: bool,
    pub words: bool,
    pub skip_next: bool,
    pub show_text: bool,
    /// The name of the app that plays.
    pub player: bool,
    /// Rows, or lines of a text.
    pub rows: u8,
    /// `max`, `within`, the field `far`, or 1 for a list with a column of times.
    pub extra: u8,
}

/// Why a layout is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Why {
    TooLarge = 1,
    NotALayout,
    Version,
    Damaged,
    Name,
    TooMany,
    String,
    Condition,
    Page,
    NoHome,
    Kind,
    Style,
    Property,
    Field,
    Value,
    Place,
    Corner,
}

impl Why {
    pub const fn words(self) -> &'static str {
        match self {
            Self::TooLarge => "it is too large",
            Self::NotALayout => "it is not a dashboard",
            Self::Version => "it is from another version",
            Self::Damaged => "its parts do not fit together",
            Self::Name => "its name is not one",
            Self::TooMany => "it has too many parts",
            Self::String => "a text is not one",
            Self::Condition => "a condition is not one",
            Self::Page => "a page is not one",
            Self::NoHome => "it has no home page",
            Self::Kind => "a kind of widget is not known",
            Self::Style => "a style is not one",
            Self::Property => "a widget has what it cannot have",
            Self::Field => "a widget cannot show that field",
            Self::Value => "a number is out of its range",
            Self::Place => "a widget is out of place",
            Self::Corner => "a widget covers the signs",
        }
    }
}

/// A layout refused, and the widget it is about, if it is about one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub why: Why,
    pub widget: Option<u8>,
}

const fn no<T>(why: Why) -> Result<T, Refused> {
    Err(Refused { why, widget: None })
}

/// One of a condition's two tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Test {
    pub field: u8,
    pub op: Op,
    pub value: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    AtMost = 1,
    Over,
    AtLeast,
    Is,
    Missing,
    Present,
}

impl Op {
    const fn from_id(id: u8) -> Option<Self> {
        Some(match id {
            1 => Self::AtMost,
            2 => Self::Over,
            3 => Self::AtLeast,
            4 => Self::Is,
            5 => Self::Missing,
            6 => Self::Present,
            _ => return None,
        })
    }
}

/// What a field is worth to a condition: not known, known, or known and a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    No,
    Yes,
    Number(i32),
}

/// A piece of a text: words, or a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Words(&'a str),
    Field(u8),
}

/// A page's place among the widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Page {
    pub first: u8,
    pub count: u8,
}

/// The bytes of a layout, to be read.
#[derive(Debug, Clone, Copy)]
pub struct Layout<'a> {
    bytes: &'a [u8],
}

impl<'a> Layout<'a> {
    /// Bytes that [`check`] has passed, now or before they were stored.
    pub const fn checked(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    fn at(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }

    fn half(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.at(at), self.at(at + 1)])
    }

    /// As it is written, or "" where it is no text.
    pub fn name(&self) -> &'a str {
        name_of(self.bytes)
    }

    pub fn pages(&self) -> usize {
        self.at(4).min(3) as usize
    }

    pub fn widgets(&self) -> usize {
        (self.at(5) as usize).min(MAX_WIDGETS)
    }

    pub fn conditions(&self) -> usize {
        (self.at(6) as usize).min(MAX_CONDITIONS)
    }

    fn strings(&self) -> usize {
        (self.at(7) as usize).min(MAX_STRINGS)
    }

    fn widgets_at(&self) -> usize {
        HEAD + 4 * self.pages()
    }

    fn conditions_at(&self) -> usize {
        self.widgets_at() + 16 * self.widgets()
    }

    fn strings_at(&self) -> usize {
        self.conditions_at() + 8 * self.conditions()
    }

    /// Home (0), left (1) or right (2), if the layout has it.
    pub fn page(&self, which: u8) -> Option<Page> {
        (0..self.pages()).map(|page| HEAD + 4 * page).find(|&at| self.at(at) == which).map(|at| Page { first: self.at(at + 1), count: self.at(at + 2) })
    }

    pub fn widget(&self, index: u8) -> Option<Widget> {
        if index as usize >= self.widgets() {
            return None;
        }
        let at = self.widgets_at() + 16 * index as usize;
        let style = self.at(at + 1);
        let flags = self.at(at + 13);
        let some = |byte: u8| (byte != 0xFF).then_some(byte);
        Some(Widget {
            kind: Kind::from_id(self.at(at))?,
            size: (style & 3).min(2),
            tier: [Tier::Trace, Tier::Quiet, Tier::Text, Tier::Peak][(style >> 2 & 3) as usize],
            align: [Align::Left, Align::Center, Align::Right, Align::Left][(style >> 4 & 3) as usize],
            x: self.half(at + 2),
            y: self.at(at + 4),
            h: self.at(at + 5),
            w: self.half(at + 6),
            text: some(self.at(at + 8)),
            field: self.at(at + 9),
            when: some(self.at(at + 10)),
            press: PRESSES.get(self.at(at + 11) as usize).copied().unwrap_or(Press::None),
            icon: self.at(at + 12),
            date: flags & 1 != 0,
            words: flags & 2 != 0,
            skip_next: flags & 4 != 0,
            show_text: flags & 8 != 0,
            player: flags & 16 != 0,
            rows: self.at(at + 14),
            extra: self.at(at + 15),
        })
    }

    /// One of the two tests of a condition; `None` where there is none.
    pub fn test(&self, condition: u8, which: usize) -> Option<Test> {
        if condition as usize >= self.conditions() || which > 1 {
            return None;
        }
        let at = self.conditions_at() + 8 * condition as usize + 4 * which;
        Some(Test { field: self.at(at), op: Op::from_id(self.at(at + 1))?, value: self.half(at + 2) })
    }

    /// Whether a condition holds, given what each field is worth. A comparison with a value
    /// that is not known does not.
    pub fn holds(&self, condition: u8, worth: &mut dyn FnMut(u8) -> Known) -> bool {
        (0..2).filter_map(|which| self.test(condition, which)).all(|test| {
            let value = worth(test.field);
            let number = match value {
                Known::Number(number) => Some(number),
                _ => None,
            };
            let against = test.value as i32;
            match test.op {
                Op::Missing => value == Known::No,
                Op::Present => value != Known::No,
                Op::AtMost => number.is_some_and(|number| number <= against),
                Op::Over => number.is_some_and(|number| number > against),
                Op::AtLeast => number.is_some_and(|number| number >= against),
                Op::Is => number == Some(against),
            }
        })
    }

    fn string(&self, index: u8) -> &'a [u8] {
        let mut at = self.strings_at();
        for _ in 0..index {
            at += 1 + self.at(at) as usize;
        }
        self.bytes.get(at + 1..at + 1 + self.at(at) as usize).unwrap_or(&[])
    }

    /// A text's pieces, in order.
    pub fn pieces(&self, index: u8) -> Pieces<'a> {
        Pieces { left: if (index as usize) < self.strings() { self.string(index) } else { &[] } }
    }

    /// Whether anything in it is about what the phone plays, on any page, shown now or not.
    pub fn follows_music(&self) -> bool {
        let of_music = |field: u8| matches!(field, field::MUSIC_TITLE..=field::MUSIC_ALBUM);
        (0..self.widgets() as u8).filter_map(|index| self.widget(index)).any(|widget| widget.kind == Kind::Music)
            || (0..self.strings() as u8).flat_map(|text| self.pieces(text)).any(|piece| matches!(piece, Piece::Field(field) if of_music(field)))
            || (0..self.conditions() as u8).any(|condition| (0..2).filter_map(|which| self.test(condition, which)).any(|test| of_music(test.field)))
    }

    /// Whether a data card is on any page. Nothing else can say anything of one.
    pub fn has_data(&self) -> bool {
        (0..self.widgets() as u8).filter_map(|index| self.widget(index)).any(|widget| widget.kind == Kind::Data)
    }

    /// Whether the widgets of a page show anything of a route: a page that does is shown while
    /// one runs, in place of the driving screen.
    pub fn follows_route(&self, page: Page) -> bool {
        let of_route = |field: u8| matches!(field, field::NAV_DISTANCE..=field::NAV_TRIP);
        (page.first..page.first.saturating_add(page.count)).filter_map(|index| self.widget(index)).any(|widget| {
            widget.kind == Kind::Turn || widget.text.is_some_and(|text| self.pieces(text).any(|piece| matches!(piece, Piece::Field(field) if of_route(field))))
        })
    }
}

fn name_of(bytes: &[u8]) -> &str {
    let name = bytes.get(12..12 + NAME).unwrap_or(&[]);
    let end = name.iter().position(|&byte| byte == 0).unwrap_or(name.len());
    core::str::from_utf8(&name[..end]).unwrap_or("")
}

/// Whether a name can be a dashboard's: 1 to 20 plain letters, not all of them spaces.
pub fn good_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= NAME && name.bytes().all(|byte| (0x20..=0x7E).contains(&byte)) && name.bytes().any(|byte| byte != b' ')
}

/// Writes another name into a layout's bytes. False, and nothing changed, if it is not one.
pub fn rename(bytes: &mut [u8], name: &str) -> bool {
    let Some(place) = bytes.get_mut(12..12 + NAME).filter(|_| good_name(name)) else { return false };
    place.fill(0);
    place[..name.len()].copy_from_slice(name.as_bytes());
    true
}

pub struct Pieces<'a> {
    left: &'a [u8],
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        let first = *self.left.first()?;
        if first == 1 {
            let field = self.left.get(1).copied().unwrap_or(0);
            self.left = self.left.get(2..).unwrap_or(&[]);
            return Some(Piece::Field(field));
        }
        let end = self.left.iter().position(|&byte| byte == 1).unwrap_or(self.left.len());
        let (words, left) = self.left.split_at(end);
        self.left = left;
        Some(Piece::Words(core::str::from_utf8(words).unwrap_or("")))
    }
}

/// Goes over every byte of a layout from anywhere. Only what passes may be drawn or stored.
pub fn check(bytes: &[u8]) -> Result<Layout<'_>, Refused> {
    if bytes.len() > MAX_BYTES {
        return no(Why::TooLarge);
    }
    if bytes.len() < HEAD || bytes[0] != 0x44 || bytes[1] != 0x4C {
        return no(Why::NotALayout);
    }
    if !(1..=VERSION).contains(&bytes[2]) {
        return no(Why::Version);
    }
    if bytes[3] != 0 || bytes[10] != 0 || bytes[11] != 0 {
        return no(Why::Damaged);
    }
    let [pages, widgets, conditions, strings] = [bytes[4] as usize, bytes[5] as usize, bytes[6] as usize, bytes[7] as usize];
    if !(1..=3).contains(&pages) || widgets > MAX_WIDGETS || conditions > MAX_CONDITIONS || strings > MAX_STRINGS {
        return no(Why::TooMany);
    }
    let layout = Layout { bytes };
    if bytes.len() != layout.strings_at() + layout.half(8) as usize {
        return no(Why::Damaged);
    }
    // The name: letters, then nothing but zeros.
    let name = &bytes[12..HEAD];
    let end = name.iter().position(|&byte| byte == 0).unwrap_or(NAME);
    if name[end..].iter().any(|&byte| byte != 0) || !good_name(layout.name()) {
        return no(Why::Name);
    }
    // The texts, one after another to the last byte.
    let mut at = layout.strings_at();
    for _ in 0..strings {
        let Some(text) = bytes.get(at).and_then(|&len| bytes.get(at + 1..at + 1 + len as usize)) else { return no(Why::String) };
        if text.is_empty() || text.len() > MAX_STRING || !good_text(text) {
            return no(Why::String);
        }
        at += 1 + text.len();
    }
    if at != bytes.len() {
        return no(Why::Damaged);
    }
    for condition in 0..conditions {
        for which in 0..2 {
            let at = layout.conditions_at() + 8 * condition + 4 * which;
            let (field, op, value) = (bytes[at], bytes[at + 1], layout.half(at + 2));
            let good = if op == 0 { which == 1 && field == 0 && value == 0 } else { holds(field).is_some() && op <= 6 && (op < 5 || value == 0) };
            if !good {
                return no(Why::Condition);
            }
        }
    }
    let (mut first, mut before) = (0usize, None);
    for page in 0..pages {
        let at = HEAD + 4 * page;
        let (which, count) = (bytes[at], bytes[at + 2] as usize);
        if which > 2 || before.is_some_and(|before| which <= before) || bytes[at + 1] as usize != first || count == 0 || bytes[at + 3] != 0 {
            return no(Why::Page);
        }
        before = Some(which);
        first += count;
        if first > widgets {
            return no(Why::Page);
        }
        if count > MAX_PAGE_WIDGETS {
            return no(Why::TooMany);
        }
    }
    if first != widgets {
        return no(Why::Page);
    }
    for index in 0..widgets {
        if let Err(why) = check_widget(&layout, index) {
            return Err(Refused { why, widget: Some(index as u8) });
        }
    }
    if layout.page(0).is_none() {
        return no(Why::NoHome);
    }
    // Version 2 brought the music, version 3 the data cards.
    if bytes[2] < 3 && layout.has_data() || bytes[2] < 2 && layout.follows_music() {
        return no(Why::Version);
    }
    Ok(layout)
}

/// Letters from space to `~` without braces, and fields that there are.
fn good_text(text: &[u8]) -> bool {
    let mut at = 0;
    while at < text.len() {
        match text[at] {
            1 => {
                at += 1;
                if text.get(at).is_none_or(|&field| holds(field).is_none()) {
                    return false;
                }
            }
            b'{' | b'}' => return false,
            0x20..=0x7E => {}
            _ => return false,
        }
        at += 1;
    }
    true
}

fn check_widget(layout: &Layout<'_>, index: usize) -> Result<(), Why> {
    let at = layout.widgets_at() + 16 * index;
    let b = |byte: usize| layout.at(at + byte);
    let widget = layout.widget(index as u8).ok_or(Why::Kind)?;
    let (kind, can) = (widget.kind, widget.kind.has());
    let can = |what: u16| can & what != 0;
    let must = |good: bool, why: Why| if good { Ok(()) } else { Err(why) };

    let style = b(1);
    must(style & 0xC0 == 0 && style & 3 != 3 && style >> 4 & 3 != 3, Why::Style)?;
    must((can(has::SIZE) || style & 3 == 0) && (can(has::ALIGN) || style & 0x30 == 0), Why::Style)?;
    must(if kind == Kind::Line { widget.tier <= Tier::Quiet } else { widget.tier >= Tier::Quiet }, Why::Style)?;
    // Small quiet words vanish in daylight.
    must(widget.tier != Tier::Quiet || !(kind == Kind::Live || (can(has::SIZE) && widget.size == 0)), Why::Style)?;

    must(can(has::TEXT) == widget.text.is_some() && can(has::FIELD) == (widget.field != 0), Why::Property)?;
    must((can(has::PRESS) || b(11) == 0) && (can(has::ICON) || widget.icon == 0), Why::Property)?;
    let flags = b(13);
    must(flags & 0xE0 == 0, Why::Property)?;
    for (bit, what) in [(1, has::DATE), (2, has::WORDS), (4, has::SKIP), (8, has::SHOW), (16, has::PLAYER)] {
        must(flags & bit == 0 || can(what), Why::Property)?;
    }
    let (least, most) = kind.least();
    must(if can(has::ROWS) { (1..=most).contains(&widget.rows) } else { widget.rows == 0 }, Why::Value)?;

    if let Some(text) = widget.text {
        must((text as usize) < layout.strings(), Why::Property)?;
        let mut said = false;
        for piece in layout.pieces(text) {
            match piece {
                Piece::Words(words) => said |= words.bytes().any(|byte| byte != b' '),
                Piece::Field(field) => {
                    must(matches!(holds(field), Some(Holds::Text | Holds::Number | Holds::Time)), Why::Field)?;
                    said = true;
                }
            }
        }
        must(said, Why::String)?;
    }
    if can(has::FIELD) {
        let what = holds(widget.field).ok_or(Why::Field)?;
        let fits = match kind {
            Kind::Number => matches!(what, Holds::Number | Holds::Time),
            Kind::List => what == Holds::List,
            Kind::Live => what == Holds::Live,
            Kind::Data => what == Holds::Data,
            _ => what == Holds::Number,
        };
        must(fits, Why::Field)?;
    }
    if let Some(condition) = widget.when {
        must((condition as usize) < layout.conditions(), Why::Property)?;
        for test in (0..2).filter_map(|which| layout.test(condition, which)) {
            let what = holds(test.field).ok_or(Why::Condition)?;
            let counted = matches!(what, Holds::Number | Holds::Time | Holds::Flag);
            must(!matches!(what, Holds::List | Holds::Live | Holds::Data) && (counted || test.op as u8 >= 5), Why::Condition)?;
        }
    }
    let events = matches!(widget.field, field::TODAY | field::AGENDA);
    let press = match (kind, b(11)) {
        (_, 0) | (Kind::Text, 3..=8) | (Kind::List | Kind::Live | Kind::Notes | Kind::Note | Kind::Music, 2) => true,
        (Kind::List, 1) => matches!(widget.field, field::TODAY | field::TODOS),
        _ => false,
    };
    must(press, Why::Property)?;
    if can(has::ICON) {
        must(matches!(widget.icon, 0..=17 | ICON_SKY) && (widget.icon != 0 || kind == Kind::Text), Why::Property)?;
    }
    let extra = match kind {
        Kind::Bar | Kind::Ring => widget.extra != 0,
        Kind::Notes | Kind::Note => true,
        Kind::Countdown => widget.extra == 0 || holds(widget.extra) == Some(Holds::Time),
        Kind::List => widget.extra == 0 || (widget.extra == 1 && events),
        _ => widget.extra == 0,
    };
    must(extra && (kind != Kind::List || !widget.skip_next || events), Why::Value)?;

    // The box: the height its rows need, inside the clear part, off the signs.
    let high = widget.h;
    let line = LINE[widget.size as usize] as u16;
    let rows = widget.rows as u16;
    let fits = match kind {
        Kind::Text | Kind::List | Kind::Music => high as u16 == line * rows,
        Kind::Notes => high as u16 == line * (rows + widget.show_text as u16),
        Kind::Live => high as u16 == 20 * rows,
        Kind::Clock | Kind::Number | Kind::Countdown => (20..=120).contains(&high),
        Kind::Icon => (16..=64).contains(&high) && widget.w == high as u16,
        Kind::Ring => (32..=120).contains(&high) && widget.w == high as u16,
        Kind::Line => high == 2,
        Kind::Bar => high == 8,
        Kind::DayLine => high == 44,
        Kind::Rain => (24..=64).contains(&high),
        Kind::Turn => high == 88,
        Kind::Focus | Kind::Note => high == 52,
        Kind::Weather => high == 24,
        Kind::Data => high as u16 == 20 + line,
    };
    let (x, y, right, bottom) = (widget.x as u32, widget.y as u16, widget.x as u32 + widget.w as u32, widget.y as u16 + high as u16);
    must(fits && widget.w >= least && x >= SAFE.0 as u32 && y >= SAFE.1 && right <= SAFE.2 as u32 && bottom <= SAFE.3, Why::Place)?;
    must(!(right > CORNER.0 as u32 && x < CORNER.2 as u32 && y < CORNER.3 && bottom > CORNER.1), Why::Corner)
}

/// CRC-32 as in ZIP: what goes with the bytes over the link and into storage.
pub fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |sum, &byte| (0..8).fold(sum ^ byte as u32, |sum, _| sum >> 1 ^ (0xEDB8_8320 & (sum & 1).wrapping_neg())))
}

#[cfg(test)]
mod tests;
