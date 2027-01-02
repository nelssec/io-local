//! Everything the phone has told the glasses. The glasses look nothing up themselves.

use heapless::string::StringView;
use heapless::{String, Vec as Points};

#[path = "history.rs"]
mod history;
pub use history::*;
use history::History;
#[path = "kept_list.rs"]
mod kept_list;
pub use kept_list::*;
pub use io_local_bt::dashboard_wire::*;

pub const MAX_TODOS: usize = 12;
pub const MAX_MEETINGS: usize = 8;
pub const MAX_AGENTS: usize = 16;
pub const MAX_QUICK_REPLIES: usize = 5;
/// Lines of one agent's terminal output kept for scrolling.
pub const MAX_OUTPUT: usize = 60;
/// Apps whose phone notifications can be switched on.
pub const MAX_NOTIFY_APPS: usize = 24;

/// Minutes in a day: an age is not counted further than this.
pub const DAY_MIN: u16 = 1440;

/// Bytes kept of what a timer is for.
pub const TIMER_LABEL: usize = 16;

/// A timer this close to its end, in milliseconds, rings although the phone has stopped naming it.
const TIMER_GRACE_MS: i32 = 2000;

/// What is said of timers that are over: all their labels, if they ended with the glasses folded.
pub const TIMER_WORDS: usize = 2 * TIMER_LABEL + 2;
/// How long one that ended with the glasses folded is still told of as they are opened.
pub const TIMER_HELD_MS: u32 = 30 * 60_000;

/// A timer is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimerOver {
    /// To be said now: what it was for.
    Say(String<TIMER_WORDS>),
    /// The glasses are folded: it is said when they are opened.
    Held,
}

/// A timer as it is saved over a restart: when it ends, in milliseconds of the glasses' own
/// clock, and its number. What it is for is not saved.
pub type SavedTimer = (u32, u32);

/// A timer running on the phone, counted down here.
#[derive(Debug, Clone)]
struct Timer {
    /// When it ends, in milliseconds of the glasses' own clock (see [`uptime`]).
    ends_ms: u32,
    /// When it ends by the phone's clock, in seconds of its day: which timer this is.
    ends_at: u32,
    label: String<TIMER_LABEL>,
}

/// How long the glasses have been running, in milliseconds, as the firmware last said.
static UPTIME_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Tell the dashboard how long the glasses have been running. Timers are counted down against
/// this, so it is given whenever one may have moved on: it need not be exact between times.
pub fn uptime(ms: u32) {
    UPTIME_MS.store(ms, core::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn uptime_ms() -> u32 {
    UPTIME_MS.load(core::sync::atomic::Ordering::Relaxed)
}

/// Lines kept for the Live page, and how far back they go. Rewinding reads only these.
pub const MAX_LIVE: usize = 48;
pub const LIVE_KEEP_S: u32 = 300;

/// What a line on the Live page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveKind {
    /// Something the glasses just heard.
    Heard,
    /// An answer or a fact that came up by itself.
    Card,
    Task,
    Reminder,
    /// More of the card, task or reminder in the line before, which was too long for one line.
    More,
}

/// The most bytes of one card shown whole: its first line and the lines that go on from it.
pub const CARD_BYTES: usize = 240;
/// A banner for a card stays this long, and this much longer for every [`BANNER_LINE_BYTES`]
/// bytes more than one line of it, but never longer than [`BANNER_LONGEST_MS`].
pub const BANNER_MS: u32 = 8_000;
pub const BANNER_MORE_MS: u32 = 2_000;
pub const BANNER_LONGEST_MS: u32 = 16_000;
/// About what one line of a banner holds.
pub const BANNER_LINE_BYTES: usize = 40;

/// How long the banner for a card of `bytes` bytes stays up, in milliseconds.
pub fn banner_ms(bytes: usize) -> u16 {
    let more = bytes.saturating_sub(1) / BANNER_LINE_BYTES;
    let more = more.min(((BANNER_LONGEST_MS - BANNER_MS) / BANNER_MORE_MS) as usize) as u32;
    (BANNER_MS + BANNER_MORE_MS * more).min(BANNER_LONGEST_MS) as u16
}

#[derive(Debug, Clone)]
pub struct LiveLine {
    pub kind: LiveKind,
    /// When it came, in seconds on a clock that starts with the first line and only goes forward.
    pub at: u32,
    pub text: String<120>,
}
pub const MAX_ROADS: usize = 60;
pub const MAX_ROAD_POINTS: usize = 32;
pub const MAX_ROUTE_POINTS: usize = 64;

/// A point on the driving map: 5 m steps east and north of the anchor, offset by 128.
pub type MapPoint = (u8, u8);

#[derive(Debug, Clone, Default)]
pub struct Road {
    pub kind: u8,
    pub points: Points<MapPoint, MAX_ROAD_POINTS>,
}

/// Where the wearer is on the driving map, and the unit vector of the way they face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pose {
    pub at: MapPoint,
    pub cos: i8,
    pub sin: i8,
}

pub(crate) fn hex(pair: &[u8]) -> Option<u8> {
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    Some(digit(*pair.first()?)? << 4 | digit(*pair.get(1)?)?)
}

/// `xxyy` per point; stops at the first thing that is not one, or when `out` is full.
fn points<const N: usize>(text: &str, out: &mut Points<MapPoint, N>) {
    out.clear();
    for quad in text.as_bytes().chunks_exact(4) {
        let (Some(x), Some(y)) = (hex(&quad[..2]), hex(&quad[2..])) else {
            break;
        };
        if out.push((x, y)).is_err() {
            break;
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Todo {
    pub title: String<80>,
    pub due: String<24>,
    /// How the phone knows it again, 1 to 0xFF_FFFF, or 0 from a Lens that does not say.
    pub tag: u32,
}

/// A to-do ticked off here that the phone has not yet answered for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Tick {
    tag: u32,
    /// The phone was told, on the link there is now.
    told: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MeetingNote {
    pub when: String<24>,
    pub title: String<64>,
    pub summary: String<240>,
    pub actions: String<240>,
}

#[derive(Debug, Clone, Default)]
pub struct Agent {
    pub status: String<12>,
    /// Without its server: the phone puts that in front for glasses that have no tabs.
    pub title: String<48>,
    /// The name of the computer it runs on, or empty if the phone did not say.
    pub server: String<24>,
    pub reply: String<300>,
    /// The command or question it is waiting on the wearer for, or empty.
    needs: String<NEEDS_BYTES>,
    /// The answers that can be given: bit `n` is set for answer `n` of [`ANSWERS`].
    needs_answers: u8,
    /// The number the phone gave what it asked, sent back with the answer.
    needs_tag: u8,
    /// Goes up whenever the phone says again what it is waiting on.
    needs_serial: u8,
}

/// The answers to an agent that is waiting, in the order of their numbers on the wire.
pub const ANSWERS: [&str; 4] = ["Yes", "Continue", "No", "Stop"];
pub const ANSWER_NO: u8 = 2;
pub const ANSWER_STOP: u8 = 3;
/// The longest pause, in minutes. A time further off than this is one that has passed.
pub const MAX_PAUSE_MIN: u16 = 720;

/// What an agent is waiting on the wearer for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Needs<'a> {
    pub text: &'a str,
    pub answers: u8,
    pub tag: u8,
}

impl Agent {
    /// What it is waiting on, while it is waiting.
    pub fn needs(&self) -> Option<Needs<'_>> {
        (self.status.as_str() == "blocked" && !self.needs.is_empty()).then_some(Needs {
            text: &self.needs,
            answers: self.needs_answers,
            tag: self.needs_tag,
        })
    }

    pub fn needs_serial(&self) -> u8 {
        self.needs_serial
    }

    fn clear_needs(&mut self) {
        self.needs.clear();
        self.needs_answers = 0;
        self.needs_serial = self.needs_serial.wrapping_add(1);
    }
}

/// A data card set up in Lens, as it stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataCard<'a> {
    /// Empty: it is not set up.
    pub label: &'a str,
    /// Empty: none has come yet.
    pub value: &'a str,
    pub old: bool,
}

/// What the phone is doing with what the glasses' microphone hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Voice {
    #[default]
    Idle,
    /// Asked to listen; the glasses' microphone is not open yet.
    Starting,
    Listening,
    Thinking,
    Translating,
}

/// Where the answer to a question from the Ask page is, from a phone that knows this page is a
/// conversation. To everything else the phone is idle meanwhile (`Board::voice`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reply {
    #[default]
    None,
    /// It is being worked out.
    Asked,
    /// It has come, and what is said next may go on from it.
    Come,
}

/// A list the phone sends one row at a time.
#[derive(Debug, Clone, Copy, Default)]
struct ListState {
    count: u8,
    rev: u8,
    /// True from the first row of a new revision until its last row arrives. Until then the rows
    /// are a mix of old and new, so nothing may be done to them. (Kept this way round so that a
    /// board with nothing on it is all zeros and takes no room in the firmware's image.)
    partial: bool,
}

impl ListState {
    const fn new() -> Self {
        Self {
            count: 0,
            rev: 0,
            partial: false,
        }
    }

    /// Record row `index` of `count` at revision `rev`. Returns false if the row has no place.
    fn place(&mut self, index: u8, count: u8, rev: u8, capacity: usize) -> bool {
        let count = count.min(capacity as u8);
        if count == 0 {
            *self = Self {
                count: 0,
                rev,
                partial: false,
            };
            return false;
        }
        if index >= count {
            return false;
        }
        if rev != self.rev || count != self.count {
            self.partial = true;
        }
        self.rev = rev;
        self.count = count;
        if index == count - 1 {
            self.partial = false;
        }
        true
    }
}

pub struct Board {
    next_event: String<128>,
    weather: String<128>,
    next_reminder: String<128>,
    agents_line: String<160>,
    heard: String<240>,
    recent_title: String<96>,
    recent_summary: String<240>,
    last_question: String<128>,
    last_answer: String<240>,
    todos_text: String<240>,
    draft: String<240>,
    status: String<96>,
    translation: String<240>,
    /// How far along `translation` and `heard` are (see `takes_interim`), and whether the phone has
    /// said so since it began translating: the page then keeps what was heard in one place.
    interim: (u8, u8, bool),
    mode: String<48>,
    tally: String<64>,
    highlight: String<240>,
    agenda: String<256>,
    rain: String<24>,
    sun: String<8>,
    place: String<32>,
    /// The minute after midnight the phone's pause ends, while one is on.
    pause_until: Option<u16>,
    /// What the phone last said since the start of whether there are coding agents to show, as
    /// (said, there are). Not an `Option<bool>`: its `None` is not zero, and one byte of the board that
    /// is not zero puts all 38 KB of it in the image.
    has_agents: (bool, bool),
    /// The timers running, in the order the phone gave them.
    timers: heapless::Vec<Timer, MAX_TIMERS>,
    /// The phone's end time of the timer that last ran out here, so that the phone naming it
    /// once more, a moment before its own clock gets there, does not start it again.
    timer_rang: Option<u32>,
    /// What timers that ended with the glasses folded were for, and when the last of them did.
    timers_held: Option<(String<TIMER_WORDS>, u32)>,
    voice: Voice,
    reply: Reply,
    /// Phone notifications shown lately, newest first. Kept by the glasses, not sent by Lens.
    history: History,

    todos: [Todo; MAX_TODOS],
    todo_list: ListState,
    /// Ticked off here, oldest first, until the phone has answered.
    ticks: heapless::Vec<Tick, MAX_TODOS>,
    /// The phone has sent its list since the link came: it can be told the next of `ticks`.
    tell: bool,
    /// What can be added here, what was, and the list as it is stored.
    own: OwnList,
    /// The data cards as the phone sent them, and when, by the glasses' clock.
    data: String<DATA_BYTES>,
    data_ms: u32,
    stale: String<64>,
    event_place: String<48>,
    meetings: [MeetingNote; MAX_MEETINGS],
    meeting_list: ListState,
    agents: [Agent; MAX_AGENTS],
    agent_list: ListState,
    nav: String<240>,
    nav_ahead: String<40>,
    nav_near: String<240>,
    nav_marks: String<40>,
    /// The wearer went back to the dashboard while this route goes on.
    aside: bool,
    /// The turn a banner was last put up for (`turn_near`), 0 while none is near.
    turn_told: u32,
    pose: Option<Pose>,
    route: Points<MapPoint, MAX_ROUTE_POINTS>,
    roads: [Road; MAX_ROADS],
    road_list: ListState,
    output: [String<64>; MAX_OUTPUT],
    output_list: ListState,
    notify: [String<80>; MAX_NOTIFY_APPS],
    notify_list: ListState,
    quick_replies: [String<24>; MAX_QUICK_REPLIES],
    quick_reply_count: u8,
    /// The Live page's lines, oldest first.
    live: heapless::Vec<LiveLine, MAX_LIVE>,
    /// The sequence number and the phone's time of day of the newest line taken.
    live_last: Option<(u8, u32)>,
    live_clock: u32,
    /// How many lines were ever taken, so the screen can tell that one arrived.
    live_count: u32,
    /// Of those, how many were not something heard.
    live_cards: u32,

    /// Goes up with every accepted value, so the screen knows to redraw.
    /// When each part was last known to be true.
    ages: crate::fresh::Ages,
    replies: crate::reply::Replies,
    revision: u32,
}

impl Default for Board {
    fn default() -> Self {
        Self::new()
    }
}

impl Board {
    pub const fn new() -> Self {
        Self {
            next_event: String::new(),
            weather: String::new(),
            next_reminder: String::new(),
            agents_line: String::new(),
            heard: String::new(),
            recent_title: String::new(),
            recent_summary: String::new(),
            last_question: String::new(),
            last_answer: String::new(),
            todos_text: String::new(),
            draft: String::new(),
            status: String::new(),
            translation: String::new(),
            interim: (0, 0, false),
            mode: String::new(),
            tally: String::new(),
            highlight: String::new(),
            agenda: String::new(),
            rain: String::new(),
            sun: String::new(),
            place: String::new(),
            pause_until: None,
            has_agents: (false, false),
            timers: heapless::Vec::new(),
            timer_rang: None,
            timers_held: None,
            history: History::new(),
            voice: Voice::Idle,
            reply: Reply::None,
            todos: [const {
                Todo {
                    title: String::new(),
                    due: String::new(),
                    tag: 0,
                }
            }; MAX_TODOS],
            todo_list: ListState::new(),
            ticks: heapless::Vec::new(),
            tell: false,
            own: OwnList::new(),
            data: String::new(),
            data_ms: 0,
            stale: String::new(),
            event_place: String::new(),
            meetings: [const {
                MeetingNote {
                    when: String::new(),
                    title: String::new(),
                    summary: String::new(),
                    actions: String::new(),
                }
            }; MAX_MEETINGS],
            meeting_list: ListState::new(),
            agents: [const {
                Agent {
                    status: String::new(),
                    title: String::new(),
                    server: String::new(),
                    reply: String::new(),
                    needs: String::new(),
                    needs_answers: 0,
                    needs_tag: 0,
                    needs_serial: 0,
                }
            }; MAX_AGENTS],
            agent_list: ListState::new(),
            nav: String::new(),
            nav_ahead: String::new(),
            nav_near: String::new(),
            nav_marks: String::new(),
            aside: false,
            turn_told: 0,
            pose: None,
            route: Points::new(),
            roads: [const {
                Road {
                    kind: 0,
                    points: Points::new(),
                }
            }; MAX_ROADS],
            road_list: ListState::new(),
            output: [const { String::new() }; MAX_OUTPUT],
            output_list: ListState::new(),
            notify: [const { String::new() }; MAX_NOTIFY_APPS],
            notify_list: ListState::new(),
            quick_replies: [const { String::new() }; MAX_QUICK_REPLIES],
            quick_reply_count: 0,
            live: heapless::Vec::new(),
            live_last: None,
            live_clock: 0,
            live_count: 0,
            live_cards: 0,
            ages: crate::fresh::Ages::new(),
            replies: crate::reply::Replies::new(),
            revision: 0,
        }
    }

    /// Take one value from the phone. Anything that is not UTF-8, or has no place, is ignored.
    pub fn apply(&mut self, field: u8, index: u8, count: u8, rev: u8, value: &[u8]) {
        let Ok(text) = core::str::from_utf8(value) else {
            return;
        };
        self.ages.arrived(field, uptime_ms());
        let at = index as usize;
        match field {
            FIELD_NEXT_EVENT => set(&mut self.next_event, text),
            FIELD_WEATHER => set(&mut self.weather, text),
            FIELD_NEXT_REMINDER => set(&mut self.next_reminder, text),
            FIELD_AGENTS => set(&mut self.agents_line, text),
            FIELD_HEARD => {
                set(&mut self.heard, text);
                self.interim.1 = index;
                self.interim.2 |= index != 0;
            }
            FIELD_RECENT_TITLE => set(&mut self.recent_title, text),
            FIELD_RECENT_SUMMARY => set(&mut self.recent_summary, text),
            FIELD_LAST_QUESTION => set(&mut self.last_question, text),
            FIELD_LAST_ANSWER => set(&mut self.last_answer, text),
            FIELD_TODOS => set(&mut self.todos_text, text),
            FIELD_DRAFT => set(&mut self.draft, text),
            FIELD_STATUS => set(&mut self.status, text),
            FIELD_TRANSLATION => {
                set(&mut self.translation, text);
                self.interim.0 = index;
                self.interim.2 |= index != 0;
            }
            FIELD_MODE => set(&mut self.mode, text),
            FIELD_TALLY => set(&mut self.tally, text),
            FIELD_HIGHLIGHT => set(&mut self.highlight, text),
            FIELD_AGENDA => set(&mut self.agenda, text),
            FIELD_RAIN => set(&mut self.rain, text),
            FIELD_SUN => set(&mut self.sun, text),
            FIELD_PLACE => set(&mut self.place, text),
            FIELD_STALE => set_parts(&mut self.stale, text),
            FIELD_EVENT_PLACE => set(&mut self.event_place, text),
            FIELD_VOICE => {
                self.voice = match text {
                    "starting" => Voice::Starting,
                    "listening" => Voice::Listening,
                    "thinking" => Voice::Thinking,
                    "translating" => Voice::Translating,
                    _ => Voice::Idle,
                };
                self.reply = match text {
                    "asking" => Reply::Asked,
                    "answered" => Reply::Come,
                    _ => Reply::None,
                };
                if self.voice != Voice::Translating {
                    self.interim = (0, 0, false);
                }
            }
            FIELD_QUICK_REPLIES => {
                let mut kept = 0;
                for part in parts(text).filter(|part| !part.is_empty()).take(MAX_QUICK_REPLIES) {
                    set(&mut self.quick_replies[kept], part);
                    kept += 1;
                }
                self.quick_reply_count = kept as u8;
            }
            FIELD_TODO => {
                if self.todo_list.place(index, count, rev, MAX_TODOS) {
                    let mut row = parts(text);
                    set(&mut self.todos[at].title, row.next().unwrap_or(""));
                    set(&mut self.todos[at].due, row.next().unwrap_or(""));
                    self.todos[at].tag = row.next().and_then(|tag| u32::from_str_radix(tag, 16).ok()).filter(|tag| *tag <= 0xFF_FFFF).unwrap_or(0);
                }
                if !self.todo_list.partial {
                    self.todos_whole();
                }
            }
            FIELD_MEETING => {
                if self.meeting_list.place(index, count, rev, MAX_MEETINGS) {
                    let mut row = parts(text);
                    let meeting = &mut self.meetings[at];
                    set(&mut meeting.when, row.next().unwrap_or(""));
                    set(&mut meeting.title, row.next().unwrap_or(""));
                    set(&mut meeting.summary, row.next().unwrap_or(""));
                    meeting.actions.clear();
                }
            }
            FIELD_MEETING_ACTIONS => {
                if rev != self.meeting_list.rev || index >= self.meeting_list.count {
                    return;
                }
                set(&mut self.meetings[at].actions, text);
            }
            FIELD_AGENT => {
                if self.agent_list.place(index, count, rev, MAX_AGENTS) {
                    let mut row = parts(text);
                    let status = row.next().unwrap_or("");
                    let title = row.next().unwrap_or("");
                    let server = row.next().unwrap_or("");
                    // It has a tab of its own: the title need not say it again.
                    let bare = title.strip_prefix(server).and_then(|rest| rest.strip_prefix(": "));
                    let title = bare.filter(|bare| !server.is_empty() && !bare.is_empty()).unwrap_or(title);
                    let agent = &mut self.agents[at];
                    // A different agent in this row: what the old one said is not this one's reply.
                    if agent.title.as_str() != clip(title, 48) || agent.server.as_str() != clip(server, 24) {
                        agent.reply.clear();
                        agent.clear_needs();
                    }
                    // What it was waiting on has been answered somewhere, or is no longer asked.
                    if status != "blocked" && !agent.needs.is_empty() {
                        agent.clear_needs();
                    }
                    set(&mut agent.status, status);
                    set(&mut agent.title, title);
                    set(&mut agent.server, server);
                }
            }
            FIELD_NAV => {
                let none = self.nav().is_empty();
                set_parts(&mut self.nav, text);
                // Another route begins in front.
                self.aside &= !none;
            }
            FIELD_NAV_NEAR => set_parts(&mut self.nav_near, text),
            FIELD_NAV_MARKS => set(&mut self.nav_marks, text),
            FIELD_NAV_AHEAD => set_parts(&mut self.nav_ahead, text),
            FIELD_NAV_POSE => {
                let bytes = text.as_bytes();
                self.pose = match (hex(bytes), hex(bytes.get(2..).unwrap_or(&[])), hex(bytes.get(4..).unwrap_or(&[])), hex(bytes.get(6..).unwrap_or(&[]))) {
                    (Some(x), Some(y), Some(cos), Some(sin)) => Some(Pose {
                        at: (x, y),
                        cos: cos as i8,
                        sin: sin as i8,
                    }),
                    _ => None,
                };
            }
            FIELD_NAV_ROUTE => points(text, &mut self.route),
            FIELD_NAV_ROAD => {
                if self.road_list.place(index, count, rev, MAX_ROADS) {
                    let road = &mut self.roads[at];
                    road.kind = text.bytes().next().map_or(3, |c| c.wrapping_sub(b'0').min(3));
                    points(text.get(1..).unwrap_or(""), &mut road.points);
                }
            }
            FIELD_AGENT_OUTPUT => {
                if self.output_list.place(index, count, rev, MAX_OUTPUT) {
                    set(&mut self.output[at], text);
                }
            }
            FIELD_NOTIFY_APP => {
                if self.notify_list.place(index, count, rev, MAX_NOTIFY_APPS) {
                    set_parts(&mut self.notify[at], text);
                }
            }
            FIELD_AGENT_REPLY => {
                if rev != self.agent_list.rev || index >= self.agent_list.count {
                    return;
                }
                set(&mut self.agents[at].reply, text);
            }
            FIELD_AGENT_NEEDS => {
                if rev != self.agent_list.rev || index >= self.agent_list.count {
                    return;
                }
                let agent = &mut self.agents[at];
                agent.clear_needs();
                let mut row = text.splitn(3, SEPARATOR as char);
                let (tag, answers, words) = (row.next().unwrap_or(""), row.next().unwrap_or(""), row.next().unwrap_or(""));
                // Anything unreadable is nothing to answer: better none than the wrong one.
                if let (Ok(tag @ 0..=63), false) = (tag.parse::<u8>(), words.is_empty()) {
                    agent.needs_tag = tag;
                    for answer in answers.split(',') {
                        if let Some(bit) = ANSWERS.iter().position(|known| known.eq_ignore_ascii_case(answer)) {
                            agent.needs_answers |= 1 << bit;
                        }
                    }
                    set(&mut agent.needs, words);
                }
            }
            FIELD_PAUSE => self.pause_until = text.parse::<u16>().ok().filter(|minute| *minute < 1440),
            FIELD_HAS_AGENTS => {
                self.has_agents = match text {
                    "1" => (true, true),
                    "0" => (true, false),
                    _ => return,
                }
            }
            FIELD_TIMERS => self.set_timers(text, uptime_ms()),
            // Nothing the phone said is different: only what is by now too old is, and that is
            // drawn when it is.
            FIELD_FRESH => {
                self.keep_later();
                return self.ages.take(text, uptime_ms());
            }
            FIELD_DATA_CARDS => {
                set_parts(&mut self.data, text);
                self.data_ms = uptime_ms();
            }
            FIELD_TODO_QUICK => self.take_quick(text),
            FIELD_TODO_ADDED => match marked(value) {
                Some(at) => self.added(at),
                None => return,
            },
            FIELD_REPLIES => {
                if !self.replies.take(text) {
                    return;
                }
            }
            FIELD_LIVE => {
                if text.is_empty() {
                    self.live.clear();
                    self.live_last = None;
                } else if !self.heard_live(text) {
                    return;
                }
            }
            _ => return,
        }
        self.revision = self.revision.wrapping_add(1);
    }

    /// How far along the translation and what was heard are, and whether this phone says so at all.
    pub fn interim(&self) -> (u8, u8, bool) {
        self.interim
    }

    /// One of the plain text fields, by its wire number.
    pub fn text(&self, field: u8) -> Option<&str> {
        Some(match field {
            FIELD_NEXT_EVENT => &self.next_event,
            FIELD_WEATHER => &self.weather,
            FIELD_NEXT_REMINDER => &self.next_reminder,
            FIELD_AGENTS => &self.agents_line,
            FIELD_HEARD => &self.heard,
            FIELD_RECENT_TITLE => &self.recent_title,
            FIELD_RECENT_SUMMARY => &self.recent_summary,
            FIELD_LAST_QUESTION => &self.last_question,
            FIELD_LAST_ANSWER => &self.last_answer,
            FIELD_TODOS => &self.todos_text,
            FIELD_DRAFT => &self.draft,
            FIELD_STATUS => &self.status,
            FIELD_TRANSLATION => &self.translation,
            FIELD_MODE => &self.mode,
            FIELD_TALLY => &self.tally,
            FIELD_HIGHLIGHT => &self.highlight,
            FIELD_AGENDA => &self.agenda,
            FIELD_RAIN => &self.rain,
            FIELD_SUN => &self.sun,
            FIELD_PLACE => &self.place,
            FIELD_EVENT_PLACE => &self.event_place,
            _ => return None,
        })
    }

    pub fn reply(&self) -> Reply {
        self.reply
    }

    /// Data card `at` (0 to 2), or `None` when the phone has said nothing of them.
    pub fn data_card(&self, at: usize) -> Option<DataCard<'_>> {
        if self.data.is_empty() || at >= DATA_CARDS {
            return None;
        }
        let mut row = parts(&self.data).skip(3 * at);
        let good_min = row.next()?.parse::<u32>().unwrap_or(0);
        let (label, value) = (row.next()?, row.next()?);
        Some(DataCard { label, value, old: uptime_ms().wrapping_sub(self.data_ms) / 60_000 >= good_min })
    }

    pub fn voice(&self) -> Voice {
        self.voice
    }

    /// While the phone's pause is on at `now` (minutes after midnight): the minutes left of it
    /// and the minute it ends. The glasses work this out themselves, so the count stays right
    /// without the phone, and a pause whose end has come is over even if the phone never said so.
    pub fn paused(&self, now: u16) -> Option<(u16, u16)> {
        let until = self.pause_until?;
        let left = (until + 1440 - now % 1440) % 1440;
        (1..=MAX_PAUSE_MIN).contains(&left).then_some((left, until))
    }

    /// Take the phone's timers (see `FIELD_TIMERS`) at `now_ms` of the glasses' own clock.
    pub fn set_timers(&mut self, text: &str, now_ms: u32) {
        let mut parts = parts(text);
        let sent = parts.next().and_then(|sent| sent.parse::<u32>().ok()).filter(|sent| *sent < 86_400);
        let before = core::mem::take(&mut self.timers);
        let mut rang = None;
        for part in parts.take(if sent.is_some() { MAX_TIMERS } else { 0 }) {
            let (ends, label) = part.split_once(' ').unwrap_or((part, ""));
            let (Some(sent), Ok(ends_at @ 0..=86_399)) = (sent, ends.parse::<u32>()) else {
                continue;
            };
            if self.timer_rang == Some(ends_at) {
                rang = self.timer_rang;
                continue;
            }
            // What is left of it by the phone's clock, 1 s to a day, is what is left of it here.
            let left_s = (ends_at + 86_399 - sent) % 86_400 + 1;
            let mut ends_ms = now_ms.wrapping_add(left_s * 1000);
            // Told again of one already counting: the earlier end is the truer, since the time
            // the words took to get here only ever makes it look later.
            if let Some(known) = before.iter().find(|timer| timer.ends_at == ends_at) {
                if (known.ends_ms.wrapping_sub(ends_ms) as i32) < 0 {
                    ends_ms = known.ends_ms;
                }
            }
            let mut timer = Timer { ends_ms, ends_at, label: String::new() };
            set(&mut timer.label, label.trim());
            let _ = self.timers.push(timer);
        }
        self.timer_rang = rang;
        // One the phone no longer names was cancelled, unless it was within a moment of its end:
        // then it ran out on the phone's clock a little before it does on this one, and still rings.
        for timer in before {
            let left = timer.ends_ms.wrapping_sub(now_ms) as i32;
            if left <= TIMER_GRACE_MS && !self.timers.iter().any(|kept| kept.ends_at == timer.ends_at) && rang != Some(timer.ends_at) {
                let _ = self.timers.push(timer);
            }
        }
    }

    /// The timer that ends soonest at `now_ms`: the seconds left of it, what it is for, and how
    /// many timers are running. One that is over and not yet said to be shows as no seconds left.
    pub fn timer(&self, now_ms: u32) -> Option<(u32, &str, usize)> {
        let left = |timer: &Timer| (timer.ends_ms.wrapping_sub(now_ms) as i32).max(0) as u32;
        let soonest = self.timers.iter().min_by_key(|timer| left(timer))?;
        Some((left(soonest).div_ceil(1000), &soonest.label, self.timers.len()))
    }

    /// Milliseconds until the soonest timer ends, none when it is over, at `now_ms`.
    pub fn timer_left_ms(&self, now_ms: u32) -> Option<u32> {
        self.timers.iter().map(|timer| (timer.ends_ms.wrapping_sub(now_ms) as i32).max(0) as u32).min()
    }

    /// A timer that is over at `now_ms`, which is then forgotten. `open`: the wearer can see it
    /// said. Those that ended while they could not are said as soon as they can, together.
    pub fn timer_rings(&mut self, now_ms: u32, open: bool) -> Option<TimerOver> {
        let over = self.timers.iter().position(|timer| (timer.ends_ms.wrapping_sub(now_ms) as i32) <= 0);
        if let Some(at) = over {
            let timer = self.timers.remove(at);
            self.timer_rang = Some(timer.ends_at);
            self.revision = self.revision.wrapping_add(1);
            if open {
                return Some(TimerOver::Say(timer.label.chars().collect()));
            }
            // One restored after a restart may have ended a while ago.
            let (words, when) = self.timers_held.get_or_insert((String::new(), timer.ends_ms));
            *when = timer.ends_ms;
            if !words.is_empty() && !timer.label.is_empty() {
                let _ = words.push_str(", ");
            }
            // As much of it as there is room for.
            let _ = timer.label.chars().try_for_each(|c| words.push(c));
            return Some(TimerOver::Held);
        }
        if !open {
            return None;
        }
        let (words, when) = self.timers_held.take()?;
        (now_ms.wrapping_sub(when) <= TIMER_HELD_MS).then_some(TimerOver::Say(words))
    }

    /// The timers running, to be saved.
    pub fn timers_to_save(&self) -> impl Iterator<Item = SavedTimer> + '_ {
        self.timers.iter().map(|timer| (timer.ends_ms, timer.ends_at))
    }

    /// Timers saved before a restart run on. Those the phone has named since are left as they are.
    pub fn restore_timers(&mut self, saved: impl Iterator<Item = SavedTimer>) {
        for (ends_ms, ends_at) in saved {
            if self.timer_rang != Some(ends_at) && !self.timers.iter().any(|timer| timer.ends_at == ends_at) {
                let _ = self.timers.push(Timer { ends_ms, ends_at, label: String::new() });
            }
        }
    }

    /// Add one line to the Live page. Returns false for a repeat or anything unreadable.
    /// Take what came as one Live line. Returns whether anything was added.
    ///
    /// The phone leaves separators out of the words, so one found in them is the start of a
    /// second line stuck to the first: each is taken as its own, and no separator is ever kept.
    fn heard_live(&mut self, text: &str) -> bool {
        let mut rest = text;
        let mut added = false;
        loop {
            let mut row = rest.splitn(4, SEPARATOR as char);
            let (Some(seq), Some(kind), Some(time), Some(tail)) = (row.next(), row.next(), row.next(), row.next()) else {
                return added;
            };
            let (Ok(seq), Ok(time)) = (seq.parse::<u8>(), time.parse::<u32>()) else {
                return added;
            };
            let next = next_live(tail, seq.wrapping_add(1));
            added |= self.add_live(seq, kind, time, tail[..next.unwrap_or(tail.len())].trim());
            match next {
                Some(at) => rest = &tail[at..],
                None => return added,
            }
        }
    }

    fn add_live(&mut self, seq: u8, kind: &str, time: u32, words: &str) -> bool {
        if !words.chars().any(|c| !c.is_control()) || time >= 86_400 || self.live_last == Some((seq, time)) {
            return false;
        }
        let kind = match kind {
            "h" => LiveKind::Heard,
            "t" => LiveKind::Task,
            "r" => LiveKind::Reminder,
            // More of the line before. With nothing before it to go on from (the first line
            // kept, or after something heard) it is shown as a card of its own.
            "+" if self.live.last().is_some_and(|line| line.kind != LiveKind::Heard) => LiveKind::More,
            // A kind from a newer phone is still something that came up by itself.
            _ => LiveKind::Card,
        };
        if let Some((_, before)) = self.live_last {
            // The phone's clock can pass midnight or be set back; this one never goes back.
            let passed = (time + 86_400 - before) % 86_400;
            self.live_clock += if passed < 43_200 { passed } else { 0 };
        }
        self.live_last = Some((seq, time));
        let at = self.live_clock;
        let old = self.live.iter().take_while(|line| line.at + LIVE_KEEP_S < at).count();
        let drop = old.max(usize::from(self.live.len() - old == MAX_LIVE));
        if drop > 0 {
            self.live.rotate_left(drop);
            self.live.truncate(self.live.len() - drop);
        }
        let mut line = LiveLine { kind, at, text: String::new() };
        set(&mut line.text, words);
        let _ = self.live.push(line);
        self.live_count = self.live_count.wrapping_add(1);
        if kind != LiveKind::Heard {
            self.live_cards = self.live_cards.wrapping_add(1);
        }
        true
    }

    /// How many lines that are not something heard have come: it changes when there is a card,
    /// a task or a reminder, or more of one, to put up as a banner.
    pub fn live_cards(&self) -> u32 {
        self.live_cards
    }

    /// The newest line if it is a card, a task or a reminder, whole: its first line and the
    /// lines that go on from it, with a space between. `None` when the newest line was heard.
    pub fn newest_card(&self) -> Option<(LiveKind, String<CARD_BYTES>)> {
        self.card_before(self.live.len())
    }

    /// The last card, task or reminder of the lines kept, whatever was heard since.
    pub fn last_card(&self) -> Option<(LiveKind, String<CARD_BYTES>)> {
        self.card_before(self.live.iter().rposition(|line| line.kind != LiveKind::Heard)? + 1)
    }

    fn card_before(&self, end: usize) -> Option<(LiveKind, String<CARD_BYTES>)> {
        let start = card_start(&self.live, end.checked_sub(1)?);
        let kind = match self.live[start].kind {
            LiveKind::Heard => return None,
            LiveKind::More => LiveKind::Card,
            kind => kind,
        };
        Some((kind, joined(&self.live[start..end])))
    }

    /// The Live page's lines, oldest first.
    pub fn live(&self) -> &[LiveLine] {
        &self.live
    }

    pub fn live_count(&self) -> u32 {
        self.live_count
    }

    pub fn todos(&self) -> &[Todo] {
        &self.todos[..self.todo_list.count as usize]
    }

    pub fn meetings(&self) -> &[MeetingNote] {
        &self.meetings[..self.meeting_list.count as usize]
    }

    /// Whether there are coding agents to show, if the phone has said (see `FIELD_HAS_AGENTS`).
    pub const fn has_agents(&self) -> Option<bool> {
        let (said, there_are) = self.has_agents;
        if said { Some(there_are) } else { None }
    }

    pub fn agents(&self) -> &[Agent] {
        &self.agents[..self.agent_list.count as usize]
    }

    /// Driving directions as the phone sent them, or "" when no route is running.
    pub fn nav(&self) -> &str {
        if self.nav.ends_with("\u{1f}map") { "" } else { &self.nav }
    }

    /// The route whose driving screen takes the place of the dashboard: none once the wearer has
    /// gone back from it, though it goes on.
    pub fn drive(&self) -> &str {
        if self.aside { "" } else { self.nav() }
    }

    /// Back to the dashboard. The route stays on the Navigation page, and its turns come as banners.
    pub fn put_aside(&mut self) {
        self.aside = true;
    }

    /// Whether a turn has just come near that nothing on the display shows: the phone, which knows
    /// what is in front here, says so in a ninth part.
    pub(crate) fn turn_near(&mut self) -> bool {
        let near = if self.nav().split(SEPARATOR as char).nth(8).is_some_and(|near| !near.is_empty()) { crate::turn_mark(self.nav()) } else { 0 };
        near != core::mem::replace(&mut self.turn_told, near) && near != 0
    }

    /// The same, or the words of the map of the streets with no route (see `map`).
    pub(crate) fn nav_text(&self) -> &str {
        &self.nav
    }

    /// The places marked on the map: see [`crate::FIELD_NAV_MARKS`].
    pub fn nav_marks(&self) -> &str {
        &self.nav_marks
    }

    /// The places found: see [`crate::FIELD_NAV_NEAR`].
    pub fn nav_near(&self) -> &str {
        &self.nav_near
    }

    /// The bends ahead: see [`crate::FIELD_NAV_AHEAD`].
    pub fn nav_ahead(&self) -> &str {
        &self.nav_ahead
    }

    /// The first of a new set of roads have come and the last has not.
    pub(crate) fn roads_coming(&self) -> bool {
        self.road_list.partial
    }

    /// Another number for each set of roads.
    pub(crate) fn roads_mark(&self) -> u32 {
        u32::from(self.road_list.rev) << 8 | u32::from(self.road_list.count)
    }

    pub fn pose(&self) -> Option<Pose> {
        self.pose
    }

    pub fn route(&self) -> &[MapPoint] {
        &self.route
    }

    /// Roads around the anchor. Shown as they arrive: half a map is better than none while driving.
    pub fn roads(&self) -> &[Road] {
        &self.roads[..(self.road_list.count as usize).min(MAX_ROADS)]
    }

    /// How many apps (rows) the wearer switched on.
    pub fn notify_count(&self) -> usize {
        (self.notify_list.count as usize).min(MAX_NOTIFY_APPS)
    }

    /// Whether the wearer asked for any phone notifications.
    pub fn wants_notifications(&self) -> bool {
        self.notify_list.count > 0
    }

    /// Whether notifications from the app with this identifier are shown, and under which name:
    /// the name the phone gave for it, or for an app only covered by `*`, none.
    pub fn notify_name(&self, app: &str) -> Option<&str> {
        if self.notify_list.partial {
            return None;
        }
        let rows = &self.notify[..(self.notify_list.count as usize).min(MAX_NOTIFY_APPS)];
        let mut others = None;
        for row in rows {
            let (id, name) = row.as_str().split_once('\u{1f}').unwrap_or((row.as_str(), ""));
            if id.eq_ignore_ascii_case(app) {
                return Some(name);
            }
            if id == "*" {
                others = Some("");
            }
        }
        others
    }

    /// The open agent's terminal output, oldest line first. Empty until the phone has sent it.
    pub fn output(&self) -> &[String<64>] {
        &self.output[..(self.output_list.count as usize).min(MAX_OUTPUT)]
    }

    pub(crate) fn replies(&self) -> &crate::reply::Replies {
        &self.replies
    }

    pub(crate) fn replies_mut(&mut self) -> &mut crate::reply::Replies {
        &mut self.replies
    }

    pub fn quick_replies(&self) -> &[String<24>] {
        &self.quick_replies[..self.quick_reply_count as usize]
    }

    /// The revision to quote when acting on a to-do, or `None` while the list is half replaced.
    pub fn todo_rev(&self) -> Option<u8> {
        (!self.todo_list.partial).then_some(self.todo_list.rev)
    }

    pub fn agent_rev(&self) -> Option<u8> {
        (!self.agent_list.partial).then_some(self.agent_list.rev)
    }

    /// How many minutes old a part of what the phone said is, once it is older than it holds good.
    pub fn old(&self, about: crate::fresh::About) -> Option<u32> {
        self.ages.old(about, uptime_ms())
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// What the phone can no longer vouch for, in its words, or "": the calendar, and the to-dos.
    pub fn stale(&self) -> (&str, &str) {
        self.stale.split_once(SEPARATOR as char).unwrap_or((&self.stale, ""))
    }

    /// The link to the phone has gone. Whatever comes next, the list is not to be acted on until the
    /// phone has sent it again: a new link counts its lists from the start, so the old list's number
    /// could be taken for the new one's. And what was told on that link may not have arrived.
    pub fn link_lost(&mut self) {
        self.todo_list.partial = true;
        self.tell = false;
        self.own.tell = false;
        for tick in &mut self.ticks {
            tick.told = false;
        }
        // Nobody is taking down what is said any more, and no answer will come by itself.
        if matches!(self.voice, Voice::Starting | Voice::Listening | Voice::Thinking) || self.reply == Reply::Asked || !self.draft.is_empty() {
            self.voice = Voice::Idle;
            self.draft.clear();
            set(&mut self.status, "Lost the phone. Ask again when it is back.");
            self.revision = self.revision.wrapping_add(1);
        }
        self.reply = Reply::None;
    }

    /// Note that the to-do with this tag was ticked off here, and whether the phone was told. False
    /// when it cannot be kept.
    pub fn ticked(&mut self, tag: u32, told: bool) -> bool {
        self.keep_soon();
        tag != 0 && (self.ticks.iter().any(|tick| tick.tag == tag) || self.ticks.push(Tick { tag, told }).is_ok())
    }

    /// The phone's list is whole. That is its answer to what it was told, and the moment to tell it
    /// what it was not: until it answers to that too, those stay off the list.
    fn todos_whole(&mut self) {
        self.ticks.retain(|tick| !tick.told);
        self.tell = !self.ticks.is_empty();
        self.own.tell = true;
        self.keep_later();
        for at in 0..self.ticks.len() {
            let tag = self.ticks[at].tag;
            if let Some(row) = self.todos().iter().position(|todo| todo.tag == tag) {
                self.drop_todo(row);
            }
        }
    }

    /// The next to-do to tell the phone of that was ticked off while it was away: one for each list
    /// it sends, so that its answer is known to be to that one.
    pub fn late_tick(&mut self) -> Option<u32> {
        if !core::mem::take(&mut self.tell) {
            return None;
        }
        let tick = self.ticks.iter_mut().find(|tick| !tick.told)?;
        tick.told = true;
        Some(tick.tag)
    }

    /// Take a to-do off the list at once, so the wearer sees it go before the phone confirms.
    /// The phone's next list replaces this one either way.
    pub fn drop_todo(&mut self, index: usize) {
        let count = self.todo_list.count as usize;
        if index >= count {
            return;
        }
        self.todos[index..count].rotate_left(1);
        self.todo_list.count -= 1;
        // The rows no longer line up with what the phone sent, so nothing more may be done to
        // them until it sends the list again.
        self.todo_list.partial = true;
        self.revision = self.revision.wrapping_add(1);
    }
}

fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split(SEPARATOR as char)
}

pub(crate) fn clip(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Keep `text`, as much of it as there is room for. Nothing that cannot be drawn is kept: a
/// control character would show on the lens as an empty square. A line break stays, since
/// the pages break lines at it and do not draw it.
fn set<const N: usize>(target: &mut String<N>, text: &str) {
    keep(target.as_mut_view(), text, '\n');
}

/// One copy of this in the firmware, not one for each length of text.
fn keep(target: &mut StringView, text: &str, but: char) {
    target.clear();
    for c in clip(text, target.capacity()).chars().filter(|c| !c.is_control() || *c == but) {
        let _ = target.push(c);
    }
}

/// `set` for a value kept whole and taken apart at its separators when it is drawn.
fn set_parts<const N: usize>(target: &mut String<N>, text: &str) {
    keep(target.as_mut_view(), text, SEPARATOR as char);
}

/// Where in the words of one Live line the next line begins, if another is stuck to it: at the
/// number before `separator kind separator digits separator`. `expected` is the number the next
/// line should have, which settles where words ending in a figure stop and the number begins.
/// Where the card that line `at` is part of starts: `at` itself unless it goes on from the
/// lines before it.
pub(crate) fn card_start(lines: &[LiveLine], at: usize) -> usize {
    let mut start = at;
    while start > 0 && lines[start].kind == LiveKind::More {
        start -= 1;
    }
    start
}

/// The words of `lines` as one text, a space between one line and the next, cut at a whole
/// character if they are more than it holds.
pub(crate) fn joined<const N: usize>(lines: &[LiveLine]) -> String<N> {
    let mut out = String::new();
    for line in lines {
        if !out.is_empty() && out.push(' ').is_err() {
            break;
        }
        for character in line.text.chars() {
            if out.push(character).is_err() {
                return out;
            }
        }
    }
    out
}

fn next_live(tail: &str, expected: u8) -> Option<usize> {
    let bytes = tail.as_bytes();
    for (at, _) in tail.match_indices(SEPARATOR as char) {
        let mut header = tail[at + 1..].splitn(3, SEPARATOR as char);
        let (Some(kind), Some(time), Some(_)) = (header.next(), header.next(), header.next()) else {
            continue;
        };
        if kind.is_empty() || time.is_empty() || !time.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let digits = bytes[..at].iter().rev().take(3).take_while(|b| b.is_ascii_digit()).count();
        // The longest run of figures that is a number a line can have, unless a shorter one is
        // the very number expected.
        let fits = |count: &usize| tail[at - count..at].parse::<u8>().is_ok();
        let is_expected = |count: &usize| tail[at - count..at].parse::<u8>() == Ok(expected);
        if let Some(count) = (1..=digits).rev().find(is_expected).or_else(|| (1..=digits).rev().find(fits)) {
            return Some(at - count);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todos(board: &mut Board, rev: u8, rows: &[&str]) {
        if rows.is_empty() {
            board.apply(FIELD_TODO, 0, 0, rev, b"");
        }
        for (index, row) in rows.iter().enumerate() {
            board.apply(FIELD_TODO, index as u8, rows.len() as u8, rev, row.as_bytes());
        }
    }

    #[test]
    fn plain_fields_keep_to_themselves_and_empty_clears() {
        let mut board = Board::new();
        board.apply(FIELD_NEXT_EVENT, 0, 0, 0, b"Next: standup at 10");
        board.apply(FIELD_WEATHER, 0, 0, 0, b"64F Clear");
        assert_eq!(board.text(FIELD_NEXT_EVENT), Some("Next: standup at 10"));
        assert_eq!(board.text(FIELD_WEATHER), Some("64F Clear"));
        assert_eq!(board.text(FIELD_LAST_ANSWER), Some(""));
        board.apply(FIELD_NEXT_EVENT, 0, 0, 0, b"");
        assert_eq!(board.text(FIELD_NEXT_EVENT), Some(""));
        assert_eq!(board.text(FIELD_WEATHER), Some("64F Clear"));
    }

    #[test]
    fn invalid_utf8_and_unknown_fields_change_nothing() {
        let mut board = Board::new();
        board.apply(FIELD_NEXT_EVENT, 0, 0, 0, b"keep");
        let before = board.revision();
        board.apply(FIELD_NEXT_EVENT, 0, 0, 0, &[0xFF, 0xFE]);
        board.apply(99, 0, 0, 0, b"unknown");
        assert_eq!(board.text(FIELD_NEXT_EVENT), Some("keep"));
        assert_eq!(board.revision(), before);
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary() {
        let mut board = Board::new();
        let long = "é".repeat(60); // 120 bytes into a 96-byte field
        board.apply(FIELD_STATUS, 0, 0, 0, long.as_bytes());
        assert_eq!(board.text(FIELD_STATUS).unwrap(), "é".repeat(48));
    }

    #[test]
    fn a_list_arrives_row_by_row_and_can_only_be_acted_on_when_whole() {
        let mut board = Board::new();
        todos(&mut board, 7, &["Send the deck\x1fTue 3:00 PM", "Call Sam\x1f"]);
        assert_eq!(board.todos().len(), 2);
        assert_eq!(board.todos()[0].title, "Send the deck");
        assert_eq!(board.todos()[0].due, "Tue 3:00 PM");
        assert_eq!(board.todos()[1].due, "");
        assert_eq!(board.todo_rev(), Some(7));

        // A new revision starts arriving: row 0 is new, row 1 is still the old one.
        board.apply(FIELD_TODO, 0, 3, 8, b"Book flights\x1f");
        assert_eq!(board.todo_rev(), None);
        board.apply(FIELD_TODO, 1, 3, 8, b"Send the deck\x1f");
        assert_eq!(board.todo_rev(), None);
        board.apply(FIELD_TODO, 2, 3, 8, b"Call Sam\x1f");
        assert_eq!(board.todo_rev(), Some(8));
        assert_eq!(board.todos().len(), 3);
    }

    #[test]
    fn count_zero_empties_a_list_and_rows_past_the_end_are_ignored() {
        let mut board = Board::new();
        todos(&mut board, 1, &["a\x1f", "b\x1f"]);
        board.apply(FIELD_TODO, 5, 2, 1, b"stray\x1f");
        assert_eq!(board.todos().len(), 2);
        todos(&mut board, 2, &[]);
        assert!(board.todos().is_empty());
        assert_eq!(board.todo_rev(), Some(2));
    }

    #[test]
    fn more_rows_than_fit_are_dropped_and_the_list_still_completes() {
        let mut board = Board::new();
        for index in 0..20u8 {
            board.apply(FIELD_TODO, index, 20, 3, b"x\x1f");
        }
        assert_eq!(board.todos().len(), MAX_TODOS);
        assert_eq!(board.todo_rev(), Some(3));
    }

    #[test]
    fn dropping_a_todo_closes_the_gap_and_locks_the_list() {
        let mut board = Board::new();
        todos(&mut board, 1, &["a\x1f", "b\x1f", "c\x1f"]);
        board.drop_todo(1);
        let titles: Vec<&str> = board.todos().iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["a", "c"]);
        assert_eq!(board.todo_rev(), None);
        todos(&mut board, 2, &["a\x1f", "c\x1f"]);
        assert_eq!(board.todo_rev(), Some(2));
    }

    #[test]
    fn meeting_actions_and_agent_replies_attach_to_their_row_and_revision() {
        let mut board = Board::new();
        board.apply(FIELD_MEETING, 0, 1, 4, b"Tue 3:00 PM\x1fRoadmap\x1fWe agreed the plan.");
        board.apply(FIELD_MEETING_ACTIONS, 0, 1, 4, b"Send the deck");
        board.apply(FIELD_MEETING_ACTIONS, 0, 1, 3, b"from an older list");
        board.apply(FIELD_MEETING_ACTIONS, 1, 1, 4, b"no such row");
        let meeting = &board.meetings()[0];
        assert_eq!(
            (meeting.when.as_str(), meeting.title.as_str(), meeting.summary.as_str()),
            ("Tue 3:00 PM", "Roadmap", "We agreed the plan.")
        );
        assert_eq!(meeting.actions, "Send the deck");

        board.apply(FIELD_AGENT, 0, 1, 9, b"done\x1fglasses");
        board.apply(FIELD_AGENT_REPLY, 0, 1, 9, b"Tests pass.");
        assert_eq!(board.agents()[0].reply, "Tests pass.");
        // Same agent, new status: its reply stays. A different agent in the row: it goes.
        board.apply(FIELD_AGENT, 0, 1, 10, b"working\x1fglasses");
        assert_eq!(board.agents()[0].reply, "Tests pass.");
        board.apply(FIELD_AGENT, 0, 1, 11, b"working\x1frelay");
        assert_eq!(board.agents()[0].reply, "");
    }

    fn live(board: &mut Board, seq: u8, kind: &str, time: u32, words: &str) {
        board.apply(FIELD_LIVE, 0, 0, 0, format!("{seq}\x1f{kind}\x1f{time}\x1f{words}").as_bytes());
    }

    #[test]
    fn live_lines_are_added_in_order_and_a_repeat_is_ignored() {
        let mut board = Board::new();
        live(&mut board, 7, "h", 54_000, "so the plan is");
        live(&mut board, 8, "c", 54_004, "Idempotent: twice is the same as once.");
        let before = board.revision();
        live(&mut board, 8, "c", 54_004, "Idempotent: twice is the same as once.");
        assert_eq!((board.live().len(), board.live_count(), board.revision()), (2, 2, before));
        // The same words said again are a new line: the number went up.
        live(&mut board, 9, "c", 54_004, "Idempotent: twice is the same as once.");
        live(&mut board, 10, "t", 54_010, "Sam: send the deck");
        live(&mut board, 11, "r", 54_012, "Dentist at 4");
        live(&mut board, 12, "x", 54_013, "a kind from a newer phone");
        let kinds: Vec<LiveKind> = board.live().iter().map(|line| line.kind).collect();
        use LiveKind::*;
        assert_eq!(kinds, [Heard, Card, Card, Task, Reminder, Card]);
        let times: Vec<u32> = board.live().iter().map(|line| line.at).collect();
        assert_eq!(times, [0, 4, 4, 10, 12, 13]);
        assert_eq!(board.live()[3].text, "Sam: send the deck");
        // Words may hold the separator's neighbours, but a line needs all four parts.
        let before = board.revision();
        for bad in ["", "13\x1fh\x1f54020", "x\x1fh\x1f54020\x1fwords", "13\x1fh\x1fnoon\x1fwords", "13\x1fh\x1f90000\x1fwords", "13\x1fh\x1f54020\x1f"] {
            if !bad.is_empty() {
                board.apply(FIELD_LIVE, 0, 0, 0, bad.as_bytes());
            }
        }
        assert_eq!((board.live().len(), board.revision()), (6, before));
        board.apply(FIELD_LIVE, 0, 0, 0, b"");
        assert!(board.live().is_empty());
        live(&mut board, 12, "h", 54_013, "taken again after forgetting");
        assert_eq!(board.live().len(), 1);
    }

    #[test]
    fn live_lines_stuck_together_are_taken_apart_and_no_separator_is_kept() {
        let mut board = Board::new();
        // Two lines in one value, and a third whose words end in a figure.
        board.apply(FIELD_LIVE, 0, 0, 0, b"11\x1fh\x1f54000\x1fso the plan is 12\x1fc\x1f54002\x1fPlatform 9 13\x1fh\x1f54003\x1fand then");
        let lines: Vec<(LiveKind, &str)> = board.live().iter().map(|line| (line.kind, line.text.as_str())).collect();
        assert_eq!(lines, [(LiveKind::Heard, "so the plan is"), (LiveKind::Card, "Platform 9"), (LiveKind::Heard, "and then")]);
        assert_eq!(board.live_count(), 3);
        // The next line by itself is still the next line, and the last of those a repeat.
        live(&mut board, 14, "h", 54_004, "after");
        live(&mut board, 14, "h", 54_004, "after");
        assert_eq!(board.live().len(), 4);
        // A figure run into the number of the line stuck after it: the number expected is 25.
        board.apply(FIELD_LIVE, 0, 0, 0, b"24\x1fh\x1f54010\x1fgate 125\x1fh\x1f54011\x1fboarding");
        assert_eq!((board.live()[4].text.as_str(), board.live()[5].text.as_str()), ("gate 1", "boarding"));
        // A separator that begins no line, and other things that cannot be drawn, are dropped.
        live(&mut board, 26, "h", 54_020, "one\x1ftwo \x07three\x1f\x7f");
        assert_eq!(board.live()[6].text, "onetwo three");
        for line in board.live() {
            assert!(!line.text.chars().any(char::is_control), "{:?}", line.text);
        }
    }

    #[test]
    fn nothing_kept_to_be_drawn_holds_a_control_character() {
        let mut board = Board::new();
        board.apply(FIELD_HEARD, 0, 0, 0, b"so\x1fthe \x00plan\tis\r\nthis");
        assert_eq!(board.text(FIELD_HEARD), Some("sothe planis\nthis"));
        board.apply(FIELD_TODO, 0, 1, 1, b"Send\x08 the deck\x1ftoday\x1b");
        assert_eq!((board.todos()[0].title.as_str(), board.todos()[0].due.as_str()), ("Send the deck", "today"));
        board.notified("Messages\x1f", "Sam\x01", "running\x1f late", 0);
        assert_eq!((board.notices()[0].app.as_str(), board.notices()[0].body.as_str()), ("Messages", "running late"));
        // The parts of a route are taken apart where they are drawn, so its separators stay.
        board.apply(FIELD_NAV, 0, 0, 0, b"670 ft\x1fTurn\x02 left");
        assert_eq!(board.nav(), "670 ft\x1fTurn left");
    }

    #[test]
    fn a_card_that_goes_on_in_further_lines_is_one_card() {
        let mut board = Board::new();
        live(&mut board, 1, "h", 1000, "what is the longest river here");
        assert_eq!((board.live_cards(), board.newest_card()), (0, None));
        // One line, as every phone before this sent a card: still a card, whole.
        live(&mut board, 2, "c", 1002, "Claude: thinking...");
        let (kind, words) = board.newest_card().unwrap();
        assert_eq!((board.live_cards(), kind, words.as_str()), (1, LiveKind::Card, "Claude: thinking..."));
        // A long answer comes as a card and the rest of it.
        live(&mut board, 3, "c", 1004, "Claude: The Columbia River is about 1,243 miles long. It starts in");
        live(&mut board, 4, "+", 1004, "British Columbia and reaches the Pacific at Astoria.");
        assert_eq!(board.live()[3].kind, LiveKind::More);
        let (kind, words) = board.newest_card().unwrap();
        assert_eq!(kind, LiveKind::Card);
        assert_eq!(
            words.as_str(),
            "Claude: The Columbia River is about 1,243 miles long. It starts in British Columbia and reaches the Pacific at Astoria."
        );
        assert_eq!(board.live_cards(), 3);
        // A task keeps its kind through the lines that go on from it.
        live(&mut board, 5, "t", 1010, "Sam: send the rollout plan");
        live(&mut board, 6, "+", 1010, "by Thursday");
        live(&mut board, 7, "+", 1010, "morning");
        let (kind, words) = board.newest_card().unwrap();
        assert_eq!((kind, words.as_str()), (LiveKind::Task, "Sam: send the rollout plan by Thursday morning"));
        // Something heard after it: there is no card to put up.
        live(&mut board, 8, "h", 1012, "okay");
        assert_eq!((board.live_cards(), board.newest_card()), (6, None));
    }

    #[test]
    fn more_with_nothing_to_go_on_from_is_a_card_and_too_much_is_cut() {
        let mut board = Board::new();
        live(&mut board, 1, "+", 1000, "the end of something");
        assert_eq!(board.live()[0].kind, LiveKind::Card);
        live(&mut board, 2, "h", 1001, "heard");
        live(&mut board, 3, "+", 1002, "after something heard");
        assert_eq!(board.live()[2].kind, LiveKind::Card);
        assert_eq!(board.newest_card().unwrap().1.as_str(), "after something heard");
        // Far more than a card holds: cut at a whole character, never a fault.
        for n in 0..5u8 {
            live(&mut board, 10 + n, if n == 0 { "c" } else { "+" }, 1010, &"é".repeat(60));
        }
        let words = board.newest_card().unwrap().1;
        assert!(words.len() <= CARD_BYTES && words.chars().all(|c| c == 'é' || c == ' '), "{words}");
    }

    #[test]
    fn a_longer_card_stays_up_longer_but_not_for_ever() {
        assert_eq!(banner_ms(0), 8_000);
        assert_eq!(banner_ms(19), 8_000);
        assert_eq!(banner_ms(BANNER_LINE_BYTES), 8_000);
        assert_eq!(banner_ms(BANNER_LINE_BYTES + 1), 10_000);
        assert_eq!(banner_ms(3 * BANNER_LINE_BYTES), 12_000);
        assert_eq!(banner_ms(CARD_BYTES), 16_000);
        assert_eq!(banner_ms(usize::MAX), 16_000);
    }

    #[test]
    fn live_keeps_the_newest_lines_of_the_last_five_minutes_and_cuts_long_ones() {
        let mut board = Board::new();
        for n in 0..60u32 {
            live(&mut board, n as u8, "h", 1000 + n, &format!("line {n}"));
        }
        assert_eq!(board.live().len(), MAX_LIVE);
        assert_eq!(board.live()[0].text, "line 12");
        assert_eq!(board.live()[MAX_LIVE - 1].text, "line 59");
        assert_eq!(board.live_count(), 60);
        // Ten minutes of quiet: everything before is too old to rewind to.
        live(&mut board, 60, "h", 1659, &"é".repeat(100));
        assert_eq!(board.live().len(), 1);
        assert_eq!(board.live()[0].text.as_str(), "é".repeat(60));
        live(&mut board, 61, "h", 1659 + LIVE_KEEP_S, "still inside five minutes");
        assert_eq!(board.live().len(), 2);
        live(&mut board, 62, "h", 1660 + LIVE_KEEP_S, "and now the first is not");
        assert_eq!(board.live().len(), 2);
    }

    #[test]
    fn live_time_goes_on_past_midnight_and_never_back() {
        let mut board = Board::new();
        live(&mut board, 0, "h", 86_390, "before midnight");
        live(&mut board, 1, "h", 5, "after");
        // The phone's clock was set back a minute.
        live(&mut board, 2, "h", 86_345, "earlier by the phone's clock");
        live(&mut board, 3, "h", 86_350, "five seconds on");
        let times: Vec<u32> = board.live().iter().map(|line| line.at).collect();
        assert_eq!(times, [0, 15, 15, 20]);
    }

    #[test]
    fn quick_replies_and_voice_state_are_read_from_text() {
        let mut board = Board::new();
        board.apply(FIELD_QUICK_REPLIES, 0, 0, 0, b"Yes\x1fContinue\x1f\x1fNo\x1fStop\x1fMore\x1fTooMany");
        let replies: Vec<&str> = board.quick_replies().iter().map(|r| r.as_str()).collect();
        assert_eq!(replies, ["Yes", "Continue", "No", "Stop", "More"]);
        for (text, voice) in [
            ("starting", Voice::Starting),
            ("asking", Voice::Idle),
            ("answered", Voice::Idle),
            ("listening", Voice::Listening),
            ("thinking", Voice::Thinking),
            ("translating", Voice::Translating),
            ("idle", Voice::Idle),
            ("anything else", Voice::Idle),
        ] {
            board.apply(FIELD_VOICE, 0, 0, 0, text.as_bytes());
            assert_eq!(board.voice(), voice);
        }
    }
}
