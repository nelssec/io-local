//! What each field of a made dashboard is worth now (`creator/FORMAT.md`, section 4), from what
//! the dashboard app holds anyway. A field that is not known is nothing, never a guess.

use core::fmt::Write;

use heapless::string::StringView;
use heapless::{String, Vec};
use io_local_app_sdk::SystemSnapshot;
use io_local_layout::{Known, Layout, Piece, Widget, field};
use io_local_ui::stroke::Glyph;

use crate::board::*;
use crate::focus::{self, SOON_MIN};
use crate::home;

/// The most of any field's words: a card.
pub(crate) const WORDS: usize = 240;

/// `text` in the letters the glasses' small font has: accents dropped, other letters left out.
pub(crate) fn fold<const N: usize>(text: &str, out: &mut String<N>) {
    fold_into(text, out.as_mut_view());
}

fn fold_into(text: &str, out: &mut StringView) {
    /// Plain letters for U+00C0 to U+017F, in order. A space is a letter with none.
    const PLAIN: &[u8; 192] = b"AAAAAA CEEEEIIIIDNOOOOO OUUUUY  aaaaaa ceeeeiiiidnooooo ouuuuy yAaAaAaCcCcCcCcDdDdEeEeEeEeEeGgGg\
GgGgHhHhIiIiIiIiIi  JjKk LlLlLl  LlNnNnNn   OoOoOo  RrRrRrSsSsSsSsTtTtTtUuUuUuUuUuUuWwYyYZzZzZz ";
    for c in text.chars() {
        let c = match c {
            ' '..='~' => c,
            '\u{c0}'..='\u{17f}' => match PLAIN[c as usize - 0xC0] {
                b' ' => continue,
                plain => plain as char,
            },
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{b7}' => '-',
            '\u{2026}' => {
                if out.push_str("...").is_err() {
                    return;
                }
                continue;
            }
            '\n' | '\t' | '\u{a0}' => ' ',
            _ => continue,
        };
        if out.push(c).is_err() {
            return;
        }
    }
}

/// "9 min", "1 h", "1 h 5 min".
pub(crate) fn span<const N: usize>(minutes: u16, out: &mut String<N>) {
    let _ = match (minutes / 60, minutes % 60) {
        (0, m) => write!(out, "{} min", m),
        (h, 0) => write!(out, "{} h", h),
        (h, m) => write!(out, "{} h {} min", h, m),
    };
}

/// How long ago, in words: "now", "2 min", "1 d+".
pub(crate) fn ago(minutes: u16) -> String<16> {
    let mut out = String::new();
    match minutes {
        0 => drop(out.push_str("now")),
        DAY_MIN.. => drop(out.push_str("1 d+")),
        _ => span(minutes, &mut out),
    }
    out
}

/// What a press on a row opens, or does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Ticks off the to-do at this place in the phone's list.
    Tick(u8),
    Todo(u8),
    Todos,
    Agenda,
    Agent(u8),
    Agents,
    Cards,
    Notice(u8),
    Notices,
    Route,
    Music,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Event,
    Reminder,
    Todo,
    /// Struck through: ticked off a moment ago.
    Done,
    AgentWaits,
    AgentDone,
    Agent,
}

/// A row of a list.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub mark: Mark,
    pub title: String<80>,
    pub due: String<16>,
    /// An event's time, for the column of times.
    pub at: String<8>,
    pub late: bool,
    pub act: Act,
}

/// A line of what is going on now.
#[derive(Debug, Clone)]
pub(crate) struct Going {
    pub icon: Glyph,
    pub words: String<64>,
    pub act: Act,
}

pub(crate) struct Facts<'a> {
    pub board: &'a Board,
    pub sys: &'a SystemSnapshot,
    pub now: u16,
    pub next: Option<home::Event<'a>>,
    then: Option<home::Event<'a>>,
    /// Events that have not begun.
    left: u8,
    pub any_event: bool,
    reminder: Option<Row>,
    pub degrees: String<8>,
    /// In small letters.
    pub sky: String<48>,
    pub glyph: Option<Glyph>,
    pub rain: Option<home::Rain>,
    /// The to-do ticked off a moment ago, by what it says.
    pub struck: Option<&'a str>,
}

impl<'a> Facts<'a> {
    pub fn new(board: &'a Board, sys: &'a SystemSnapshot, struck: Option<&'a str>) -> Self {
        let text = |field| board.text(field).unwrap_or("");
        let now = sys.hour as u16 * 60 + sys.minute as u16;
        let mut ahead = home::events(board).filter(|event| event.start > now);
        let (next, then) = (ahead.next(), ahead.next());
        let left = (next.is_some() as usize + then.is_some() as usize + ahead.count()).min(255) as u8;

        let line = text(FIELD_NEXT_REMINDER);
        let reminder = focus::reminder_row(line, sys).map(|(row, _)| {
            // The title again, with its accented letters.
            let line = line.strip_prefix("Next: ").unwrap_or(line).trim();
            let mut title = String::new();
            fold(home::cut_once(line, " \u{b7} ").map_or(line, |(title, _)| title), &mut title);
            Row { mark: Mark::Reminder, title, due: row.due, at: String::new(), late: row.late, act: Act::Todos }
        });

        // "64°F Clear · H 68° L 54°", or with rain on the way "Rain in 12 min · 64°F".
        let (mut degrees, mut words) = home::weather(board);
        let rain = home::rain(text(FIELD_RAIN), now);
        if degrees.is_empty()
            && let Some((_, second)) = home::cut_once(text(FIELD_WEATHER), " \u{b7} ").or_else(|| home::cut_once(text(FIELD_WEATHER), " - "))
        {
            for c in second.chars().take_while(|c| c.is_ascii_digit() || *c == '-') {
                let _ = degrees.push(c);
            }
        }
        let glyph = (!words.is_empty() || !degrees.is_empty()).then(|| if rain.is_some() { Glyph::Rain } else { focus::sky_glyph(&words, sys.hour) });
        if let Some(rain) = &rain {
            words.clear();
            let _ = words.push_str(&rain.words);
        }
        words.make_ascii_lowercase();
        Self { board, sys, now, next, then, left, any_event: home::events(board).next().is_some(), reminder, degrees, sky: words, glyph, rain, struck }
    }

    fn text(&self, field: u8) -> &'a str {
        self.board.text(field).unwrap_or("")
    }

    pub fn linked(&self) -> bool {
        self.sys.ble_connected
    }

    pub fn wait(&self) -> Option<u16> {
        self.next.map(|event| event.start - self.now)
    }

    /// The next event begins in minutes.
    pub fn soon(&self) -> bool {
        self.wait().is_some_and(|wait| wait <= SOON_MIN)
    }

    /// The first agent that waits for an answer.
    fn waits(&self) -> Option<&'a Agent> {
        self.board.agents().iter().find(|agent| agent.status == "blocked")
    }

    /// The phone's one line about its agents, up to the first dash, if it says that one waits.
    fn waits_line(&self) -> Option<&'a str> {
        let line = self.text(FIELD_AGENTS);
        let line = home::cut_once(line, " - ").map_or(line, |(first, _)| first);
        (line.starts_with("Needs you") || line.ends_with("need you")).then_some(line)
    }

    pub fn agents_wait(&self) -> u16 {
        let counted = self.board.agents().iter().filter(|agent| agent.status == "blocked").count() as u16;
        match self.waits_line() {
            Some(line) if counted == 0 => line.split(' ').next().and_then(|count| count.parse().ok()).unwrap_or(1),
            _ => counted,
        }
    }

    pub fn late_reminder(&self) -> bool {
        self.reminder.as_ref().is_some_and(|row| row.late)
    }

    pub fn age(&self, notice: usize) -> Option<u16> {
        self.board.notices().get(notice).map(|notice| notice.age_min(self.now))
    }

    /// Minutes until the timer that ends first does.
    fn timer(&self) -> Option<u16> {
        self.board.timer(uptime_ms()).map(|(left, ..)| left.div_ceil(60).min(u16::MAX as u32) as u16)
    }

    /// What a number, a time or a flag is worth.
    pub fn number(&self, field: u8) -> Option<i32> {
        let phone = self.linked();
        Some(match field {
            field::TIME if self.sys.clock_known => self.now as i32,
            field::NEXT_START => self.next?.start as i32,
            field::NEXT_IN_MIN => self.wait()? as i32,
            field::NEXT_LEAVE => self.next?.leave? as i32,
            field::THEN_START => self.then?.start as i32,
            field::EVENTS_LEFT if phone => self.left as i32,
            field::TODOS_COUNT if phone => self.board.todos().len() as i32,
            field::REMINDER_LATE => self.reminder.as_ref()?.late as i32,
            field::TEMP => self.degrees.parse().ok()?,
            field::RAIN_IN_MIN => self.rain.as_ref()?.bars.iter().position(|bar| *bar > 0)? as i32 * 5,
            field::SUNSET => self.text(FIELD_SUN).parse::<u16>().ok().filter(|minute| *minute < DAY_MIN)? as i32,
            field::AGENTS_WAITING if phone => self.agents_wait() as i32,
            field::BATTERY => self.sys.battery_left_pct.min(self.sys.battery_right_pct) as i32,
            field::PHONE_BATTERY if phone => self.sys.phone_battery_pct as i32,
            field::LINKED => phone as i32,
            field::TIMER_IN_MIN => self.timer()? as i32,
            field::NOTIFICATIONS_COUNT => self.board.notices().len() as i32,
            field::NOTIFICATIONS_NEW => self.board.unread() as i32,
            field::NOTIFICATION_AGE_MIN => self.age(0)? as i32,
            field::MUSIC_PLAYING if self.has_music() => crate::playing().playing as i32,
            _ => return None,
        })
    }

    /// Adds a field's words to `out`. False, with nothing added, when it is not known.
    pub fn words<const N: usize>(&self, field: u8, out: &mut String<N>) -> bool {
        let before = out.len();
        let nav = |part: usize| self.board.nav().split('\u{1f}').nth(part).unwrap_or("");
        match field {
            field::TIME => home::clock_now(self.sys, out),
            field::NEXT_START | field::NEXT_LEAVE | field::THEN_START | field::SUNSET => {
                let Some(minute) = self.number(field) else { return false };
                home::clock_words(minute as u16, false, out);
            }
            field::DATE => {
                if !self.sys.clock_known {
                    return false;
                }
                const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                let month = MONTHS.get(self.sys.month.wrapping_sub(1) as usize).copied().unwrap_or("");
                let _ = write!(out, "{} {} {}", self.sys.weekday_zh(), self.sys.day, month);
            }
            field::WEEKDAY => drop(out.push_str(self.sys.weekday_zh())),
            field::NEXT_TITLE => fold(self.next.map_or("", |event| event.title), out),
            field::NEXT_IN => {
                if let Some(wait) = self.wait() {
                    let _ = out.push_str("in ");
                    span(wait, out);
                }
            }
            field::NEXT_DUE => match (self.wait(), self.next) {
                (Some(wait), _) if self.soon() => span(wait, out),
                (_, Some(event)) => home::clock_words(event.start, false, out),
                _ => {}
            },
            field::THEN_TITLE => fold(self.then.map_or("", |event| event.title), out),
            field::TODOS_LINE => match self.board.todos().len() {
                0 => {}
                1 => drop(out.push_str("1 to-do")),
                count => drop(write!(out, "{} to-dos", count)),
            },
            field::REMINDER => {
                if let Some(row) = &self.reminder {
                    fold(&row.title, out);
                    if !row.due.is_empty() {
                        let _ = out.push_str(", ");
                        let _ = out.push_str(&row.due);
                    }
                }
            }
            field::SKY => fold(&self.sky, out),
            field::PLACE => fold(self.text(FIELD_PLACE), out),
            field::AGENTS_LINE if self.linked() => {
                fold(self.text(FIELD_AGENTS), out);
                if out.len() == before {
                    let _ = out.push_str("No agents running");
                }
            }
            field::AGENT_NEEDS => self.needs(out),
            field::AGENT_WHAT => fold(self.waits().and_then(|agent| agent.needs()).map_or("", |needs| needs.text), out),
            field::CARD => match self.board.last_card() {
                Some((_, words)) => fold(&words, out),
                None => fold(self.text(FIELD_HIGHLIGHT), out),
            },
            field::NAV_DISTANCE => fold(nav(0), out),
            field::NAV_ROAD => fold(nav(1), out),
            field::NAV_TRIP => fold(nav(2), out),
            field::TIMER_NAME => fold(self.board.timer(uptime_ms()).map_or("", |(_, label, _)| label), out),
            field::NOTIFICATIONS_LINE => {
                if self.board.unread() > 0 {
                    let _ = write!(out, "{} new", self.board.unread());
                }
            }
            field::NOTIFICATION_APP => fold(self.board.notices().first().map_or("", |notice| &notice.app), out),
            field::NOTIFICATION_FROM => fold(self.board.notices().first().map_or("", |notice| &notice.from), out),
            field::NOTIFICATION_AGE => {
                if let Some(age) = self.age(0) {
                    let _ = out.push_str(&ago(age));
                }
            }
            field::MUSIC_TITLE => fold(crate::playing().name(), out),
            field::MUSIC_STATE if self.has_music() => drop(out.push_str(if crate::playing().playing { "Playing" } else { "Paused" })),
            field::MUSIC_ARTIST if self.has_music() => fold(&crate::playing().artist, out),
            field::MUSIC_ALBUM if self.has_music() => fold(&crate::playing().album, out),
            field::MUSIC_APP if self.has_music() => fold(&crate::playing().player, out),
            _ => match self.number(field) {
                Some(number) => drop(write!(out, "{}", number)),
                None => return false,
            },
        }
        out.len() > before
    }

    /// Whether the phone plays something or has paused it.
    pub fn has_music(&self) -> bool {
        crate::playing().is_something()
    }

    /// "Atlas needs you", if one does.
    fn needs<const N: usize>(&self, out: &mut String<N>) {
        if let Some(agent) = self.waits() {
            let name = agent.title.split(':').next().unwrap_or("");
            fold(if name.is_empty() { "An agent" } else { name }, out);
            let _ = out.push_str(" needs you");
        } else if let Some(line) = self.waits_line() {
            match line.strip_prefix("Needs you: ") {
                Some(name) => {
                    fold(name, out);
                    let _ = out.push_str(" needs you");
                }
                None => fold(line, out),
            }
        }
    }

    pub fn known(&self, field: u8) -> Known {
        if let Some(number) = self.number(field) {
            return Known::Number(number);
        }
        let known = match field {
            field::SKY_ICON => self.glyph.is_some(),
            _ => self.words(field, &mut String::<WORDS>::new()),
        };
        if known { Known::Yes } else { Known::No }
    }

    /// The words of a text widget: nothing when one field in it is not known.
    pub fn text_of(&self, layout: &Layout<'_>, widget: &Widget, out: &mut String<256>) -> bool {
        for piece in widget.text.into_iter().flat_map(|text| layout.pieces(text)) {
            match piece {
                Piece::Words(words) => drop(out.push_str(words)),
                Piece::Field(field) => {
                    if !self.words(field, out) {
                        return false;
                    }
                }
            }
        }
        !out.is_empty()
    }

    /// Whether what a widget shows cannot wait.
    pub fn urgent(&self, layout: &Layout<'_>, widget: &Widget) -> bool {
        use io_local_layout::Kind;
        match widget.kind {
            Kind::Text | Kind::Number | Kind::Countdown => {
                let uses = |from: u8, to: u8| {
                    (from..=to).contains(&widget.field)
                        || widget.text.into_iter().flat_map(|text| layout.pieces(text)).any(|piece| matches!(piece, Piece::Field(field) if (from..=to).contains(&field)))
                };
                (self.soon() && uses(field::NEXT_TITLE, field::NEXT_LEAVE))
                    || (uses(field::AGENT_NEEDS, field::AGENT_WHAT) && self.agents_wait() > 0)
                    || (uses(field::REMINDER, field::REMINDER_LATE) && self.late_reminder())
            }
            Kind::Focus => self.soon() && self.linked(),
            Kind::Live => self.linked() && self.agents_wait() > 0,
            Kind::Turn => {
                let distance = self.board.nav().split('\u{1f}').next().unwrap_or("");
                distance.strip_suffix(" ft").and_then(|feet| feet.parse::<u16>().ok()).is_some_and(|feet| feet < 100)
            }
            Kind::List if widget.field == field::AGENTS => self.agents_wait() > 0,
            Kind::List => self.rows(widget).0.iter().any(|row| row.late),
            _ => false,
        }
    }

    /// The rows a list shows, and how many there are in all.
    pub fn rows(&self, widget: &Widget) -> (Vec<Row, 8>, usize) {
        let (mut out, mut count) = (Vec::new(), 0usize);
        let room = widget.rows.min(8) as usize;
        let mut add = |row: &dyn Fn() -> Row| {
            count += 1;
            if out.len() < room {
                let _ = out.push(row());
            }
        };
        let list = widget.field;
        if list == field::AGENTS {
            for waiting in [true, false] {
                for (at, agent) in self.board.agents().iter().enumerate().filter(|(_, agent)| (agent.status == "blocked") == waiting) {
                    add(&|| {
                        let (mut title, mut due) = (String::new(), String::new());
                        fold(&agent.title, &mut title);
                        fold(crate::status_words(&agent.status), &mut due);
                        let mark = match agent.status.as_str() {
                            "blocked" => Mark::AgentWaits,
                            "done" => Mark::AgentDone,
                            _ => Mark::Agent,
                        };
                        Row { mark, title, due, at: String::new(), late: waiting, act: Act::Agent(at as u8) }
                    });
                }
            }
            return (out, count);
        }
        let (events, todos, times) = (list != field::TODOS, list != field::AGENDA, widget.extra == 1);
        let late = |todo: &Todo| focus::starts_with(&todo.due, "overdue");
        // What is late comes first, whatever it is.
        for first in [true, false] {
            if events && !first {
                for event in home::events(self.board).filter(|event| event.start > self.now).skip(widget.skip_next as usize) {
                    add(&|| {
                        let (mut title, mut due, mut at) = (String::new(), String::new(), String::new());
                        fold(event.title, &mut title);
                        home::clock_words(event.start, false, &mut at);
                        if times { span(event.end.saturating_sub(event.start), &mut due) } else { drop(due.push_str(&at)) }
                        Row { mark: Mark::Event, title, due, at, late: false, act: Act::Agenda }
                    });
                }
            }
            if let Some(row) = self.reminder.as_ref().filter(|row| list == field::TODAY && row.late == first) {
                add(&|| row.clone());
            }
            for (at, todo) in self.board.todos().iter().enumerate().filter(|(_, todo)| todos && late(todo) == first) {
                add(&|| {
                    let row = focus::todo_row(todo, at);
                    let mut title = String::new();
                    fold(&todo.title, &mut title);
                    let done = self.struck == Some(todo.title.as_str());
                    let act = if widget.press == io_local_layout::Press::Tick { Act::Tick(at as u8) } else { Act::Todo(at as u8) };
                    Row { mark: if done { Mark::Done } else { Mark::Todo }, title, due: row.due, at: String::new(), late: row.late, act }
                });
            }
        }
        (out, count)
    }

    /// What is going on now.
    pub fn going(&self, all: bool) -> Vec<Going, 3> {
        let mut out = Vec::new();
        if self.linked() && self.agents_wait() > 0 {
            let mut words = String::new();
            self.needs(&mut words);
            let at = self.board.agents().iter().position(|agent| agent.status == "blocked").unwrap_or(0) as u8;
            let _ = out.push(Going { icon: Glyph::Spark, words, act: Act::Agent(at) });
        }
        if all {
            if let Some(line) = focus::timer_line(self.board) {
                let mut words = String::new();
                fold(&line, &mut words);
                let _ = out.push(Going { icon: Glyph::Timer, words, act: Act::Agenda });
            }
            if self.board.unread() > 0 {
                let mut words = String::new();
                let _ = write!(words, "{} new", self.board.unread());
                let _ = out.push(Going { icon: Glyph::Bell, words, act: Act::Notices });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_with_accents_become_plain_ones() {
        let mut out = String::<80>::new();
        fold("Caf\u{e9} \u{c5}ngstr\u{f6}m \u{160}koda \u{17b}\u{f3}\u{142}\u{107} \u{201c}ok\u{201d} \u{2013} it\u{2019}s\u{2026} \u{1f600}\u{4f60}", &mut out);
        assert_eq!(out, "Cafe Angstrom Skoda Zolc \"ok\" - it's... ");
    }
}
