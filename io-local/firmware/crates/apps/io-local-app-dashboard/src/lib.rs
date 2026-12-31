#![cfg_attr(not(test), no_std)]
//! The dashboard: what the phone knows, on the glasses, and a way to act on it with the crown.
//!
//! Turn the crown to move, press to choose, tap the temple to leave. Turning back past the first
//! row of anything goes up a level, but only when it is meant: the list stops, and after a rest
//! one turn asks and a second one leaves (`io_local_app_sdk::edge`). The phone (Lens) sends every word shown here and does every
//! lookup; the glasses keep what they were last told and report what the wearer did.
//!
//! A question or a prompt is spoken to the glasses' own microphone. The phone takes it down: it is
//! asked to, says what was heard, and sends that or lets it go. Ask is a conversation: see `talk`.

mod board;
pub mod focus;
pub mod fresh;
pub mod home;
pub mod horizon;
mod hud;
mod live;
pub mod look;
pub mod made;
pub mod map;
mod marks;
mod music;
mod notices;
mod phone;
mod reply;
mod road;
mod sides;
mod talk;
pub mod turns;

pub use board::*;
pub use music::{now_playing, playing};
pub use notices::doing;
pub use phone::{FOLLOWED, phone_alert};
pub use reply::{reply_asks, reply_failed, reply_frame, reply_from, reply_overdue};

use heapless::{String, Vec};
use io_local_anim::DefaultAnimBank;
use io_local_app_sdk::edge::{Edge, EdgeGuard};
use io_local_app_sdk::{
    AppCapabilities, AppId, AppInput, DashboardAction, DashboardActionKind, DashboardView, HoldUse, IoLocalApp, ShellCmd,
    ShellCmdQueue, SystemSnapshot,
};
use io_local_layout::link::Keep;
use io_local_protocol::system::ClockSync;
use io_local_protocol::time::seconds;
use io_local_ui::motion::MotionPolicy;
use io_local_ui::{HitTable, RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, luma};

// The firmware's single-core executor and the desktop simulator both access this cooperatively.
// Raw pointers avoid creating multiple `static mut` references under Rust 2024's lint rules.
static mut BOARD: Board = Board::new();

pub fn board() -> &'static Board {
    unsafe { &*core::ptr::addr_of!(BOARD) }
}

fn board_mut() -> &'static mut Board {
    unsafe { &mut *core::ptr::addr_of_mut!(BOARD) }
}

/// Take one value from the phone (see `io_local_bt::dashboard_wire`).
pub fn update(field: u8, index: u8, count: u8, rev: u8, value: &[u8]) {
    board_mut().apply(field, index, count, rev, value);
}

/// Back to the dashboard, with the route going on ([`board::Board::put_aside`]).
pub fn put_route_aside() {
    board_mut().put_aside();
}

/// The banner to put up for a card, a task or a reminder that has just come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardBanner {
    /// What it is: "Card", "To-do" or "Reminder"; of a turn, how far it is.
    pub title: &'static str,
    /// All of its words: its first line and the lines that go on from it.
    pub words: String<CARD_BYTES>,
    /// How long to show it, longer the more there is to read.
    pub ms: u16,
}

/// [`update`], and the banner to put up if what came was a card, a task or a reminder, or
/// more of the one before (then the banner is the whole of it so far, in place of the one
/// already up). What is merely heard never gives one.
pub fn update_for_banner(field: u8, index: u8, count: u8, rev: u8, value: &[u8]) -> Option<CardBanner> {
    if field == FIELD_REPLIED {
        return board_mut().replies_mut().outcome(core::str::from_utf8(value).ok()?);
    }
    if field == FIELD_LIVE && let Some(banner) = called(value) {
        return Some(banner);
    }
    let before = board().live_cards();
    update(field, index, count, rev, value);
    if field == FIELD_NAV && board_mut().turn_near() {
        let (title, rest) = board().nav().split_once('\u{1f}')?;
        let mut words = String::new();
        push_clipped(&mut words, rest.split('\u{1f}').next()?);
        return Some(CardBanner { title, ms: board::BANNER_MS as u16, words });
    }
    if board().live_cards() == before {
        return None;
    }
    let (kind, words) = board().newest_card()?;
    let title = match kind {
        LiveKind::Task => "To-do",
        LiveKind::Reminder => "Reminder",
        _ => "Card",
    };
    Some(CardBanner { title, ms: banner_ms(words.len()), words })
}

/// How long the box says that it listens, with nothing said after the wake phrase.
pub const CALLED_MS: u16 = 8_000;
/// How long a question stays up with no answer: the phone says before that that none came.
pub const ASKED_MS: u16 = 45_000;

/// The box for "Hey Claude": kind "w", it was heard, and "q", what was asked, while the answer is
/// made. It is only shown, over any page, and is no line of the Live page. The answer is a card.
fn called(value: &[u8]) -> Option<CardBanner> {
    let mut row = core::str::from_utf8(value).ok()?.splitn(4, SEPARATOR as char);
    let (_, kind, _, said) = (row.next()?, row.next()?, row.next()?, row.next()?);
    let mut words = String::new();
    let ms = match kind {
        "w" => CALLED_MS,
        "q" => ASKED_MS,
        _ => return None,
    };
    push_clipped(&mut words, said);
    if kind == "q" {
        let _ = words.push_str(" \n Thinking...");
    }
    Some(CardBanner { title: "Ask", words, ms })
}

/// Take one plain field from the phone.
pub fn update_feed(field: u8, value: &[u8]) {
    update(field, 0, 0, 0, value);
}

/// Read one plain field (host tools and tests; the firmware only renders it).
pub fn feed_value(field: u8) -> Option<&'static str> {
    board().text(field)
}

/// Forget everything the phone said (host tools and tests).
/// Keep a phone notification that was just shown, for the history screen.
pub fn notified(app: &str, from: &str, body: &str, minute: u16) {
    board_mut().notified(app, from, body, minute);
}

/// The time of day last given by `clock`, in minutes after midnight; `NO_TIME` until it is known.
static CLOCK_MINUTE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(NO_TIME as u32);

/// A time of day that is not known, in place of minutes after midnight.
pub const NO_TIME: u16 = u16::MAX;

/// Tell the dashboard the time, for the part of the firmware that has no clock of its own.
pub fn clock(hour: u8, minute: u8) {
    CLOCK_MINUTE.store(hour as u32 * 60 + minute as u32, core::sync::atomic::Ordering::Relaxed);
}

/// `notified`, stamped with the time last given by `clock` (host tools and tests).
pub fn notified_now(app: &str, from: &str, body: &str) {
    notified(app, from, body, CLOCK_MINUTE.load(core::sync::atomic::Ordering::Relaxed) as u16);
}

/// What the phone says about a notification that is, or is to be, in the history.
#[derive(Debug, Clone, Copy)]
pub enum FromPhone<'a> {
    New(Seen<'a>),
    Changed(Seen<'a>),
    /// Told again after a new connection.
    Old(Seen<'a>),
    Gone(u32),
    Acted { uid: u32, taken: bool },
    /// The connection is lost.
    Lost,
}

/// Keep the history as the phone has it, stamped with the time last given by `clock`. Returns
/// whether it is something to put a banner up for.
pub fn from_phone(said: FromPhone<'_>) -> bool {
    let minute = CLOCK_MINUTE.load(core::sync::atomic::Ordering::Relaxed) as u16;
    let board = board_mut();
    match said {
        FromPhone::New(seen) => return board.notice_new(&seen, minute),
        FromPhone::Changed(seen) => board.notice_changed(&seen, minute),
        FromPhone::Old(seen) => board.notice_old(&seen),
        FromPhone::Gone(uid) => board.notice_gone(uid),
        FromPhone::Acted { uid, taken } => board.notice_acted(uid, taken),
        FromPhone::Lost => board.unlink_notices(),
    }
    false
}

/// The kept notifications count as looked at (host tools; the firmware's are, when opened).
pub fn read_notices() {
    board_mut().mark_read();
}

pub fn reset() {
    let _ = (made::choose(None), made::preview(None, 0));
    *board_mut() = Board::new();
    now_playing(&io_local_bt::ams::NowPlaying::new());
    uptime(0);
}

/// A timer that has run out by the time last given to `uptime`: what it was for. It is then
/// forgotten, so each is told of once. The firmware asks this even while the display is off,
/// and puts up the banner that wakes it.
pub fn timer_rings() -> Option<String<TIMER_WORDS>> {
    match timer_over(true)? {
        TimerOver::Say(words) => Some(words),
        TimerOver::Held => None,
    }
}

/// `timer_rings` for glasses that may be folded: not `open`, it is held until they are.
pub fn timer_over(open: bool) -> Option<TimerOver> {
    board_mut().timer_rings(uptime_ms(), open)
}

/// Timers saved before a restart ([`Board::timers_to_save`]), given back.
pub fn restore_timers(saved: impl Iterator<Item = SavedTimer>) {
    board_mut().restore_timers(saved);
}

/// The link to the phone has gone (see [`Board::link_lost`]).
pub fn link_lost() {
    board_mut().link_lost();
}

/// What to tell the phone of a to-do ticked off while it was away, once it is back and has sent its
/// list. To be asked whenever `timer_rings` is, whatever the display shows.
pub fn late_tick() -> Option<DashboardAction> {
    let [_, index, rev, arg] = board_mut().late_tick()?.to_be_bytes();
    Some(DashboardAction { kind: DashboardActionKind::TodoLate, index, rev, arg })
}

/// A to-do added on the glasses, to tell the phone of. To be asked whenever `late_tick` is.
pub fn late_add() -> Option<Add> {
    board_mut().late_add()
}

/// What is to be done about the list on the storage chip at `now_ms`.
pub fn list_keeping(now_ms: u32) -> Keeping {
    board().list_keeping(now_ms)
}

/// At the start: the list saved before it, from `place` of the store. `clock` is the time by the
/// glasses' clock in seconds from the start of 2020, 0 if it is not known.
pub fn load_list(shelf: &mut impl Keep, place: u8, clock: u32) {
    board_mut().load_list(shelf, place, clock);
}

/// One step of saving it: at most one page is written, and `list_keeping` says if there is more.
pub fn keep_list(shelf: &mut impl Keep, place: u8, clock: u32) {
    board_mut().keep_list(shelf, place, clock);
}

/// The store was not in reach: try again in `ms`.
pub fn list_waits(ms: u32) {
    board_mut().list_waits(ms);
}

/// How long the firmware may leave it before giving `uptime` and asking `timer_rings` again, in
/// milliseconds: until the countdown next shows a new second while the display is `showing`
/// it, else until the soonest timer ends. `u32::MAX` when no timer is running.
pub fn timer_wait_ms(showing: bool) -> u32 {
    let Some(left_ms) = board().timer_left_ms(uptime_ms()) else {
        return u32::MAX;
    };
    if showing { (left_ms + 999) % 1000 + 1 } else { left_ms }.max(20)
}

/// "TIMER 9:58", "TIMER 1:04:09", and " +1" after it for each further timer; nothing when no
/// timer is running.
fn timer_words() -> String<24> {
    use core::fmt::Write;
    let mut words = String::new();
    if let Some((left, _, count)) = board().timer(uptime_ms()) {
        let _ = match (left / 3600, left / 60 % 60, left % 60) {
            (0, minutes, seconds) => write!(words, "TIMER {}:{:02}", minutes, seconds),
            (hours, minutes, seconds) => write!(words, "TIMER {}:{:02}:{:02}", hours, minutes, seconds),
        };
        if count > 1 {
            let _ = write!(words, " +{}", count - 1);
        }
    }
    words
}

/// What turning the crown on the resting dashboard brings up: the things the app menu (one
/// press from there) has no item for, and Ask and Translate, which are in both. To-dos, Live,
/// Agents and the day are opened from the app menu.
const MENU: [&str; 4] = ["Notifications", "Ask", "Translate", "Pause 30 min"];
const MENU_NOTICES: u8 = 0;
const MENU_ASK: u8 = 1;
const MENU_TRANSLATE: u8 = 2;
/// Not a page: a press asks the phone to keep and send nothing it hears for a while, or while
/// it is doing that, to listen again.
const MENU_PAUSE: u8 = 3;
/// Minutes the menu's pause lasts.
pub const PAUSE_MINUTES: u8 = 30;
/// Seconds after an agent says what it is waiting on before a press can answer it, so a press
/// meant for what was on the screen a moment before answers nothing.
pub const NEEDS_SETTLE_S: f32 = 1.0;

/// `Listen` argument: a question for the assistant, or a prompt for an agent.
/// With `LISTEN_ASK` the index says how it came about: see `talk`.
const LISTEN_ASK: u8 = 0;
const LISTEN_AGENT: u8 = 1;
/// The name of a place, or what kind of place; what is found comes in [`FIELD_NAV_NEAR`].
pub const LISTEN_PLACE: u8 = 2;
/// Lines the crown moves an agent's output by.
const OUTPUT_STEP: u8 = 3;
/// Seconds one click of the crown goes back through what was heard on the Live page.
pub const REWIND_STEP_S: u32 = 15;
/// Seconds a rewound Live page waits for the crown before it follows what is said again.
pub const REWIND_IDLE_S: f32 = 20.0;
/// Seconds after a line arrives that the Live page keeps the display on.
pub const LIVE_AWAKE_S: f32 = 30.0;

const BODY_LINES: usize = 5;
const TEXT_X: f32 = 24.0;
const TEXT_WIDTH: f32 = 492.0;
const HEADER_Y: f32 = 14.0;
const RULE_TOP_Y: f32 = 27.0;
const BODY_Y: f32 = 48.0;
const LINE_HEIGHT: f32 = 27.0;
const RULE_BOTTOM_Y: f32 = 176.0;
const FOOTER_Y: f32 = 192.0;
const BODY_SIZE: u8 = 15;
const SMALL_SIZE: u8 = 13;
/// What an agent is waiting on, when it is too long for four lines of the usual size: five
/// smaller ones, which hold the most the phone sends.
const NEEDS_SMALL_SIZE: u8 = SMALL_SIZE;
const NEEDS_SMALL_STEP: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Glance,
    Menu,
    Todos,
    Meetings,
    Agents,
    /// One agent: what it last said, and the ways to answer it.
    Agent,
    /// The open agent's terminal output, scrolled with the crown.
    Output,
    Translate,
    Ask,
    /// Phone notifications that came in lately, newest first.
    Notices,
    /// One of them opened, with its buttons on the phone.
    Notice,
    /// What is being said and the cards that come up by themselves, as they arrive. The crown
    /// goes back through the last few minutes.
    Live,
    /// The short list of what can be added to the to-dos here, with or without the phone.
    Add,
}

/// Where a spoken question or prompt has got to. The phone drives this; the glasses show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// The microphone is being opened.
    Starting,
    Listening,
    Thinking,
    Draft,
    /// The question was sent, and the answer has not come.
    Asked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Normal,
    Bright,
    Dim,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String<96>,
    pub tone: Tone,
}

/// The words on the lens: one top line, up to five body lines, one bottom line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Screen {
    /// True for the resting dashboard, which is drawn as a clock, a weather card and one card of
    /// what is next, not as plain lines.
    pub home: bool,
    pub header: String<64>,
    /// The soonest timer counting down, "TIMER 9:58", or empty. Bright, beside the top line.
    pub timer: String<24>,
    pub lines: Vec<Line, BODY_LINES>,
    pub footer: String<64>,
}

#[derive(Debug, Clone, Default)]
pub struct DashboardApp {
    view: View,
    /// Selected row in the menu.
    menu_at: u8,
    /// The app menu opened this page, not the list: Ask and Translate then go home from it.
    launched: bool,
    /// Selected row in the list on screen (to-dos, meetings or agents).
    at: u8,
    /// The agent that is open.
    agent: u8,
    /// Selected answer for the open agent: 0 is "Speak", then the one-press answers.
    option: u8,
    /// First line shown of the open agent's output.
    scroll: u8,
    show_actions: bool,
    /// A short message from the glasses themselves, shown on the bottom line for a moment.
    flash: String<64>,
    flash_left_s: f32,
    /// Ask the phone for everything the next time there is a chance to.
    refresh_due: bool,
    /// The clock and link state last seen, so the screen redraws when they change.
    seen: (u8, u8, bool),
    /// A mark of all that the resting dashboard shows, taken each tick while it is in front.
    home_mark: Option<u64>,
    /// Clicks of the crown the Live page is rewound by; 0 follows what is said.
    rewind: u8,
    /// The time of the newest line when rewinding began, which the clicks count back from.
    rewind_from: u32,
    rewind_idle_s: f32,
    /// How many Live lines had arrived at the last look, and how long ago the last one came.
    live_seen: u32,
    live_quiet_s: f32,
    /// What the open agent was last known to be waiting on (see `Agent::needs_serial`), whether
    /// the page was showing that, and for how long it has.
    needs_seen: u8,
    needs_shown: bool,
    needs_age_s: f32,
    /// The answer sent to what the open agent is waiting on, until the phone says more.
    sent: Option<u8>,
    /// "Look around": whether the wearer has it on, where the view is, and what is to the left
    /// and to the right of home.
    look_on: bool,
    look: look::LookAround,
    look_pages: [Option<look::Page>; 2],
    /// What moves on the dashboard, and whether things move at all now.
    moves: focus::HomeMotion,
    /// The to-do chosen on the resting dashboard, and the one ticked off there a moment ago.
    tick_off: focus::TickOff,
    policy: MotionPolicy,
    /// So that turning a little too far does not leave a page.
    edge: EdgeGuard,
    /// With a made dashboard as home: a mark of all it shows, and what the crown is on.
    made_mark: Option<u64>,
    made_at: made::Choice,
    /// The driving screen, asked for from a made dashboard that shows the route itself.
    driving: bool,
    /// It is drawn dim (`SystemSnapshot::night`).
    night: bool,
    /// The time at the last tick, for [`Self::look_in_ms`].
    now_ms: u32,
    /// The history of the phone's notifications: where the crown is in it.
    reading: notices::Reading,
    /// The conversation on the Ask page.
    talk: talk::Talk,
    /// How things were before the last press; see `undo_press`.
    before: Before,
}

/// What a press that acts at once can change, as it was before it.
#[derive(Debug, Clone, Default)]
struct Before {
    view: View,
    menu_at: u8,
    at: u8,
    agent: u8,
    option: u8,
    scroll: u8,
    show_actions: bool,
    rewind: u8,
    needs_seen: u8,
    needs_shown: bool,
    needs_age_s: f32,
    sent: Option<u8>,
    unread: u8,
    reading: notices::Reading,
    tick_off: focus::TickOff,
    made_at: made::Choice,
    driving: bool,
}

/// "PAUSED 29m" while the phone keeps and sends nothing it hears, else nothing.
fn pause_words(sys: &SystemSnapshot) -> String<16> {
    use core::fmt::Write;
    let mut words = String::new();
    if let Some((left, _)) = board().paused(sys.hour as u16 * 60 + sys.minute as u16) {
        let _ = write!(words, "PAUSED {}m", left);
    }
    words
}

/// The answers that can be given to what an agent is waiting on, by their numbers.
fn answers(needs: &Needs<'_>) -> Vec<u8, 4> {
    (0..ANSWERS.len() as u8).filter(|answer| needs.answers & (1 << answer) != 0).collect()
}

impl DashboardApp {
    pub const fn new() -> Self {
        Self {
            view: View::Glance,
            menu_at: 0,
            launched: false,
            at: 0,
            agent: 0,
            option: 0,
            scroll: 0,
            show_actions: false,
            flash: String::new(),
            flash_left_s: 0.0,
            refresh_due: false,
            seen: (0, 0, false),
            home_mark: None,
            rewind: 0,
            rewind_from: 0,
            rewind_idle_s: 0.0,
            live_seen: 0,
            live_quiet_s: LIVE_AWAKE_S,
            needs_seen: 0,
            needs_shown: false,
            needs_age_s: 0.0,
            sent: None,
            look_on: false,
            look: look::LookAround::new(),
            look_pages: [None, None],
            moves: focus::HomeMotion::new(),
            tick_off: focus::TickOff::new(),
            policy: MotionPolicy::Full,
            edge: EdgeGuard::new(),
            night: false,
            made_mark: None,
            made_at: made::Choice::NONE,
            driving: false,
            now_ms: 0,
            reading: notices::Reading::new(),
            talk: talk::Talk::new(),
            before: Before {
                view: View::Glance,
                menu_at: 0,
                at: 0,
                agent: 0,
                option: 0,
                scroll: 0,
                show_actions: false,
                rewind: 0,
                needs_seen: 0,
                needs_shown: false,
                needs_age_s: 0.0,
                sent: None,
                unread: 0,
                reading: notices::Reading::new(),
                tick_off: focus::TickOff::new(),
                made_at: made::Choice::NONE,
                driving: false,
            },
        }
    }

    fn keep_before(&mut self) {
        self.before = Before {
            view: self.view,
            menu_at: self.menu_at,
            at: self.at,
            agent: self.agent,
            option: self.option,
            scroll: self.scroll,
            show_actions: self.show_actions,
            rewind: self.rewind,
            needs_seen: self.needs_seen,
            needs_shown: self.needs_shown,
            needs_age_s: self.needs_age_s,
            sent: self.sent,
            unread: board().unread() as u8,
            reading: self.reading,
            tick_off: self.tick_off.clone(),
            made_at: self.made_at,
            driving: self.driving,
        };
    }

    /// The crown was turned past the end of a page: whether that leaves it.
    fn leaves(&mut self, back: bool, sys: &SystemSnapshot) -> bool {
        self.edge.past(back, sys.now_ms) == Edge::Leave
    }

    /// How soon the next tick is wanted, so that the hint at the end of a page goes in time.
    pub fn look_in_ms(&self) -> Option<u32> {
        let edge = [self.edge.look_in_ms(self.now_ms), self.talk.due_in(self.now_ms)].into_iter().flatten().min();
        if !self.on_made() {
            return edge;
        }
        // On a made page nothing is drawn while a to-do ticked off can be had back, or while the
        // crown rests on a row: only the end of either is waited for.
        let undo = self.tick_off.ticked().map(|ticked| focus::UNDO_MS.saturating_sub(ticked.ms).max(50));
        [edge, undo, self.made_at.look_in_ms()].into_iter().flatten().min()
    }

    /// A made dashboard is what the resting dashboard shows now.
    fn on_made(&self) -> bool {
        self.view == View::Glance && !(self.driving && !board().drive().is_empty()) && made::is_home()
    }

    /// The to-do ticked off a moment ago, by what it says: struck through on a made page.
    fn struck(&self) -> Option<&str> {
        self.tick_off.ticked().map(|ticked| ticked.title.as_str())
    }

    /// The page of the made dashboard the crown acts on, if one is in front.
    fn made_page(&self) -> Option<u8> {
        if !self.on_made() {
            return None;
        }
        match self.look_page() {
            None => Some(made::home_page()),
            Some(look::Page::Made) => Some(if self.look.at() < 0.0 { 1 } else { 2 }),
            Some(_) => None,
        }
    }

    /// Draws a made dashboard's home, what is beside it, and the signs over both.
    fn draw_made<B: RenderBackend>(&self, painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot) {
        let home = made::home_page();
        let px = if self.look_live() { self.look_px() } else { 0.0 };
        if px.abs() < sides::PAGE_W {
            painter.with_offset(-px, 0.0, |painter| made::draw_page(painter, 0, home, sys, self.struck(), self.made_at.on(home), self.look_live() && px == 0.0));
        }
        let mut signs = px.abs() < sides::PAGE_W;
        if px == 0.0 {
            if self.look_live() {
                let sides = self.look_sides();
                let moves = self.moves.frame(self.policy);
                sides::draw_edges(painter, self.look_pages, [self.look.hint(-1, sides), self.look.hint(1, sides)], moves.edge);
            }
        } else {
            let side: i8 = if px < 0.0 { -1 } else { 1 };
            let from = side as f32 * sides::PAGE_W - px;
            match self.look_pages[if side < 0 { 0 } else { 1 }] {
                Some(look::Page::Made) => {
                    let which = if side < 0 { 1 } else { 2 };
                    painter.with_offset(from, 0.0, |painter| made::draw_page(painter, 1, which, sys, self.struck(), self.made_at.on(which), false));
                    signs = true;
                }
                Some(page) => self.draw_side(painter, page, side, from, sys),
                None => {}
            }
        }
        if signs {
            made::draw_signs(painter, sys);
        }
    }

    /// One of the glasses' own side pages, `from` pixels aside.
    fn draw_side<B: RenderBackend>(&self, painter: &mut StereoPainter<'_, B>, page: look::Page, side: i8, from: f32, sys: &SystemSnapshot) {
        let beside = {
            // The words are larger and the page narrower than the other pages: measured
            // as if on a page as much wider as this one is narrower, they break to fit it.
            let wider = TEXT_WIDTH / (sides::SIDE_RIGHT - sides::SIDE_LEFT);
            let measure = |text: &str| painter.measure_text(text, sides::SIDE_BODY_SIZE).0 * wider;
            sides::screen(page, sys, &measure)
        };
        painter.with_offset(from, 0.0, |painter| sides::draw_page(painter, page, &beside, side, sys));
    }

    /// A press on a made page: does what the row the crown is on says, or has back the to-do
    /// ticked off a moment ago. False when there is neither: a press is then the app menu.
    fn press_made(&mut self, which: u8, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) -> bool {
        if self.tick_off.ticked().is_some() {
            self.tick_off.settled();
            return true;
        }
        let Some(on) = self.made_at.on(which) else { return false };
        let act = made::hits(which, sys, None).iter().find(|hit| (hit.0, hit.1) == on).map(|hit| hit.2.act);
        self.made_at = made::Choice::NONE;
        let Some(act) = act else { return false };
        let (view, at) = match act {
            made::Act::Tick(todo) => {
                self.tick_off.tick_at(todo, board().todos());
                return true;
            }
            made::Act::Todo(at) => (View::Todos, at),
            made::Act::Todos => (View::Todos, 0),
            made::Act::Agenda => (View::Meetings, 0),
            made::Act::Agent(at) => (View::Agents, at),
            made::Act::Agents => (View::Agents, 0),
            made::Act::Cards => (View::Live, 0),
            made::Act::Notice(at) => (View::Notices, at),
            made::Act::Notices => (View::Notices, 0),
            made::Act::Music => {
                let _ = cmds.push(ShellCmd::OpenApp { app: AppId::Music, anchor: (270.0, 110.0) });
                return true;
            }
            made::Act::Route => {
                if board().drive().is_empty() {
                    let _ = cmds.push(ShellCmd::OpenApp { app: AppId::Nav, anchor: (270.0, 110.0) });
                } else {
                    self.driving = true;
                }
                return true;
            }
        };
        if view == View::Notices {
            self.open_notices(at);
        }
        self.rewind = 0;
        self.show_actions = false;
        self.at = at;
        self.view = view;
        true
    }

    /// What the open agent is waiting on the wearer for, if anything.
    fn open_needs(&self) -> Option<Needs<'static>> {
        board().agents().get(self.agent as usize).and_then(|agent| agent.needs())
    }

    /// Where the selection rests on the open agent's page. When the agent is waiting on an
    /// answer that is No, or failing that Stop, or its output: never an answer that lets it go on.
    fn resting_option(&self) -> u8 {
        let Some(needs) = self.open_needs() else {
            return 0;
        };
        let answers = answers(&needs);
        let on = |wanted: u8| answers.iter().position(|answer| *answer == wanted);
        on(ANSWER_NO).or_else(|| on(ANSWER_STOP)).unwrap_or(answers.len()) as u8
    }

    /// Start the open agent's page afresh, as it now is.
    fn rest_agent(&mut self) {
        self.needs_seen = board().agents().get(self.agent as usize).map_or(0, |agent| agent.needs_serial());
        self.needs_shown = self.open_needs().is_some();
        self.needs_age_s = 0.0;
        self.sent = None;
        self.option = self.resting_option();
    }

    /// The phone said again what the open agent is waiting on: whatever was chosen or sent was
    /// about something else. A page that neither showed nor shows such a thing is left alone.
    fn sync_needs(&mut self) {
        if !matches!(self.view, View::Agent | View::Output) {
            return;
        }
        if self.needs_changed() {
            self.rest_agent();
        }
        self.needs_seen = board().agents().get(self.agent as usize).map_or(0, |agent| agent.needs_serial());
    }

    /// Whether the phone has said again what the open agent is waiting on since this page was
    /// last put in order, in a way that matters to it.
    fn needs_changed(&self) -> bool {
        let serial = board().agents().get(self.agent as usize).map_or(0, |agent| agent.needs_serial());
        serial != self.needs_seen && (self.needs_shown || self.open_needs().is_some())
    }

    /// The selection and the answer sent, as they are to be shown. What the phone said a moment
    /// ago may not have been taken in yet (that happens on the next tick or turn of the crown):
    /// the screen must not show the old selection against the new words even for one frame.
    fn chosen(&self) -> (u8, Option<u8>) {
        if self.needs_changed() { (self.resting_option(), None) } else { (self.option, self.sent) }
    }

    /// How far back the Live page is rewound, in seconds; 0 when it follows what is said.
    pub fn rewound_s(&self) -> u32 {
        if self.view == View::Live { self.rewind as u32 * REWIND_STEP_S } else { 0 }
    }

    /// The Live lines to show: all of them, or when rewound those up to that moment.
    fn live_lines(&self) -> &'static [LiveLine] {
        let lines = board().live();
        if self.rewind == 0 {
            return lines;
        }
        let until = self.rewind_from.saturating_sub(self.rewind as u32 * REWIND_STEP_S);
        // At least the oldest line: the furthest back there is to go.
        let shown = lines.iter().take_while(|line| line.at <= until).count().max(1);
        &lines[..shown.min(lines.len())]
    }

    /// One click of the crown on the Live page: back through what was heard, or towards now.
    fn rewind_by(&mut self, back: bool) {
        let lines = board().live();
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return;
        };
        self.rewind_idle_s = 0.0;
        if self.rewind == 0 {
            if !back {
                return;
            }
            self.rewind_from = last.at;
        }
        if !back {
            self.rewind -= 1;
            return;
        }
        let most = self.rewind_from.saturating_sub(first.at).div_ceil(REWIND_STEP_S);
        if (self.rewind as u32) < most {
            self.rewind += 1;
        } else {
            self.say("That is as far back as it goes.");
        }
    }

    /// "Look around" is at work: it is switched on, and the resting dashboard is what shows.
    fn look_live(&self) -> bool {
        self.look_on && self.view == View::Glance && self.stage() == Stage::Idle && board().drive().is_empty() && !made::previewing()
    }

    fn look_sides(&self) -> look::Sides {
        look::Sides { left: self.look_pages[0].is_some(), right: self.look_pages[1].is_some() }
    }

    /// How far the view is from home, in whole pixels: to the right positive.
    fn look_px(&self) -> f32 {
        let px = self.look.at() * sides::PAGE_W;
        (px + if px < 0.0 { -0.5 } else { 0.5 }) as i32 as f32
    }

    /// The side page in front, if one is: for tests and the simulator too.
    pub fn look_page(&self) -> Option<look::Page> {
        let at = self.look.at();
        if !self.look_live() || at.abs() < 0.5 {
            return None;
        }
        self.look_pages[if at < 0.0 { 0 } else { 1 }]
    }

    /// Open what the side page in front shows. False when no side page is in front, or it is
    /// one with nothing to open.
    fn open_side(&mut self) -> bool {
        let view = match self.look_page() {
            Some(look::Page::Card) => {
                self.rewind = 0;
                View::Live
            }
            Some(look::Page::Answer) => View::Ask,
            Some(look::Page::Notices) => {
                self.open_notices(0);
                View::Notices
            }
            Some(look::Page::Todos) => View::Todos,
            Some(look::Page::Today | look::Page::Made) | None => return false,
        };
        self.at = 0;
        self.show_actions = false;
        self.launched = false;
        self.view = view;
        true
    }

    /// The resting dashboard, and with "Look around" on what is beside it: home slid aside by
    /// as much as the head has turned, the side page coming in after it.
    fn draw_strip<B: RenderBackend>(&self, painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot) {
        let home = focus::focus(board(), sys, self.tick_off.shown(self.policy));
        let mut moves = self.moves.frame(self.policy);
        moves.ticking = self.tick_off.ticking(&home.choosable(), self.policy);
        if !self.look_live() {
            focus::draw_moving(painter, &home, &moves);
            return;
        }
        let px = self.look_px();
        if px == 0.0 {
            focus::draw_moving(painter, &home, &moves);
            let sides = self.look_sides();
            sides::draw_edges(painter, self.look_pages, [self.look.hint(-1, sides), self.look.hint(1, sides)], moves.edge);
            return;
        }
        let side: i8 = if px < 0.0 { -1 } else { 1 };
        if px.abs() < sides::PAGE_W {
            painter.with_offset(-px, 0.0, |painter| focus::draw_moving(painter, &home, &moves));
        }
        if let Some(page) = self.look_pages[if side < 0 { 0 } else { 1 }] {
            self.draw_side(painter, page, side, side as f32 * sides::PAGE_W - px, sys);
        }
    }

    /// Works out the marks of the made pages in view, if anything they show may have changed.
    fn mark_made(&self, sys: &SystemSnapshot) -> u64 {
        let mut mark = StateHasher::new();
        mark.write_u64(made::refresh(0, made::home_page(), sys, self.struck()));
        if self.look_live() {
            let at = self.look.at();
            if at != 0.0 && self.look_pages[if at < 0.0 { 0 } else { 1 }] == Some(look::Page::Made) {
                mark.write_u64(made::refresh(1, if at < 0.0 { 1 } else { 2 }, sys, self.struck()));
            }
        }
        made::signs_mark(sys, &mut mark);
        mark.finish()
    }

    pub fn view(&self) -> View {
        self.view
    }

    fn stage(&self) -> Stage {
        if !matches!(self.view, View::Ask | View::Agent) {
            return Stage::Idle;
        }
        let board = board();
        match board.voice() {
            Voice::Starting => Stage::Starting,
            Voice::Listening => Stage::Listening,
            Voice::Thinking => Stage::Thinking,
            _ if self.view == View::Ask && board.reply() == Reply::Asked => Stage::Asked,
            _ if !board.text(FIELD_DRAFT).unwrap_or("").is_empty() => Stage::Draft,
            _ => Stage::Idle,
        }
    }

    /// Listening for what is said to the answer on the page, which stays there meanwhile.
    fn following(&self) -> bool {
        self.view == View::Ask
            && self.talk.alone()
            && matches!(self.stage(), Stage::Starting | Stage::Listening)
            && !board().text(FIELD_LAST_ANSWER).unwrap_or("").is_empty()
    }

    fn say(&mut self, text: &str) {
        self.flash.clear();
        push_clipped(&mut self.flash, text);
        self.flash_left_s = 3.0;
    }

    /// Report something the wearer did. Returns false, and says why, if it cannot be sent.
    fn act(
        &mut self,
        sys: &SystemSnapshot,
        cmds: &mut ShellCmdQueue,
        kind: DashboardActionKind,
        index: u8,
        rev: Option<u8>,
        arg: u8,
    ) -> bool {
        if !sys.ble_connected {
            self.say("Phone not connected.");
            return false;
        }
        let Some(rev) = rev else {
            self.say("Updating. Try again.");
            return false;
        };
        let action = DashboardAction {
            kind,
            index,
            rev,
            arg,
        };
        if cmds.push(ShellCmd::SendDashboardAction(action)).is_err() {
            self.say("Busy. Try again.");
            return false;
        }
        true
    }

    /// Tell the phone that to-do `index` is done, or with no phone there keep that until it is back.
    fn done(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue, index: u8, rev: Option<u8>) -> bool {
        let tag = board().todos().get(index as usize).map_or(0, |todo| todo.tag);
        if !sys.ble_connected && board_mut().ticked(tag, false) {
            return true;
        }
        let told = self.act(sys, cmds, DashboardActionKind::TodoDone, index, rev, 0);
        // Told on a link that then drops, it is told once more: the phone knows it by its tag.
        if told {
            board_mut().ticked(tag, true);
        }
        told
    }

    /// A press on a row of the to-dos after the phone's: one that waits is had back while the phone
    /// is away, and the last opens what can be added.
    fn press_own(&mut self, row: usize, sys: &SystemSnapshot) {
        if row < board().waiting().len() {
            if sys.ble_connected {
                return self.say("Being added. Tick it off in a moment.");
            }
            board_mut().take_back(row);
            self.at = self.at.min(board().todo_rows().saturating_sub(1) as u8);
            self.say("Not added.");
        } else if board().can_add() {
            self.at = 0;
            self.view = View::Add;
        }
    }

    /// The chosen quick item becomes a to-do that waits for the phone, or goes to it at once.
    fn add_own(&mut self, sys: &SystemSnapshot) {
        let title = board().quick().nth(self.at as usize);
        let Some(row) = board_mut().add(title, clock_s(sys), sys.ble_connected) else {
            return self.say("Not added: too many wait for the phone.");
        };
        let mut said = String::<64>::new();
        push_clipped(&mut said, if sys.ble_connected { "Added: " } else { "Added, phone told later: " });
        push_clipped(&mut said, title.unwrap_or(LATER));
        self.view = View::Todos;
        self.at = (board().todos().len() + row) as u8;
        self.say(&said);
    }

    /// The rows of the to-dos: the phone's, those that wait, and "Add". Returns what a press does.
    fn todo_list(&self, screen: &mut Screen, measure: &dyn Fn(&str) -> f32) -> &'static str {
        use core::fmt::Write;
        let board = board();
        let (todos, waiting, at) = (board.todos(), board.waiting(), self.at as usize);
        if !waiting.is_empty() {
            let _ = write!(screen.header, " - {} waiting", waiting.len());
        }
        if todos.is_empty() && waiting.is_empty() {
            let stale = board.stale().1;
            wrap(&mut screen.lines, if stale.is_empty() { "Nothing to do." } else { stale }, Tone::Dim, 1, measure);
        }
        if board.todo_rows() == 0 {
            return "Turn up: home";
        }
        list(&mut screen.lines, board.todo_rows(), at, measure, |row, out| {
            if let Some(todo) = todos.get(row) {
                push_clipped(out, &todo.title);
                if !todo.due.is_empty() {
                    push_clipped(out, " - ");
                    push_clipped(out, &todo.due);
                }
            } else if let Some(add) = waiting.get(row - todos.len()) {
                // The small sign of one the phone does not have yet.
                push_clipped(out, "+ ");
                let minute = add.at / 60 % 1440;
                let _ = match board.quick().find(|title| quick_tag(title) == add.tag) {
                    Some(title) => out.push_str(title).map_err(|_| core::fmt::Error),
                    None => write!(out, "{} {:02}:{:02}", if add.tag == 0 { LATER } else { "Item from" }, minute / 60, minute % 60),
                };
            } else {
                push_clipped(out, "Add");
            }
        });
        if at < todos.len() {
            "Press: done - turn up: home"
        } else if at < todos.len() + waiting.len() {
            "Waits for the phone - press: take back"
        } else {
            "Press: add a to-do - turn up: home"
        }
    }

    fn open_menu(&mut self, row: u8) {
        self.view = View::Menu;
        self.menu_at = row;
        self.launched = false;
    }

    /// Stop anything the phone is doing for the view being left.
    fn leave(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        // (An answer on its way still comes: the resting dashboard shows it.)
        if !matches!(self.stage(), Stage::Idle | Stage::Asked) {
            self.act(sys, cmds, DashboardActionKind::DiscardDraft, 0, Some(0), 0);
        }
        if self.view == View::Translate && board().voice() == Voice::Translating {
            self.act(sys, cmds, DashboardActionKind::Translate, 0, Some(0), 0);
        }
    }

    fn turn(&mut self, step: i16, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        let back = step < 0;
        self.edge.seen(sys.crown_moved_ms, sys.crown_new_turn);
        let new_turn = self.edge.rested(sys.now_ms);
        if self.stage() != Stage::Idle {
            self.edge.moved(sys.now_ms);
            // Turning the crown throws a draft away, or stops listening, instead of sending it.
            let stops = self.following() || self.stage() == Stage::Asked;
            if self.act(sys, cmds, DashboardActionKind::DiscardDraft, 0, Some(0), 0) {
                self.say(if stops { "Stopped." } else { "Discarded." });
            }
            return;
        }
        // At the end of a page this is asked first; anything else is a move on it.
        let at_end = match self.view {
            View::Menu => back && self.menu_at == 0,
            View::Todos | View::Meetings | View::Agents | View::Notices | View::Add => back && self.at == 0,
            // Once an answer is sent there is nothing left to choose.
            View::Agent => back && (self.option == 0 || self.sent.is_some()),
            View::Notice => back && self.reading.at_start(),
            // Nothing to move on: either way is out.
            View::Translate | View::Ask => true,
            View::Glance if self.drives() && !self.on_made() => back,
            View::Glance | View::Output | View::Live => false,
        };
        if at_end {
            if self.leaves(back, sys) {
                self.turn_out(sys, cmds);
            }
            return;
        }
        self.edge.moved(sys.now_ms);
        match self.view {
            // On a made page it goes down whatever there can be pressed, in the same way.
            View::Glance if self.made_page().is_some() => {
                let which = self.made_page().unwrap_or(0);
                // While one is ticked off and can be had back, the crown chooses nothing.
                if self.tick_off.ticked().is_none() && self.made_at.turn(back, which, &made::hits(which, sys, None), new_turn) {
                    self.open_menu(0);
                }
            }
            // On the resting dashboard the crown goes down the to-dos that have a row, and
            // past the last of them, with a new turn, to the list of what else there is. Up from
            // rest there is nothing. (While a route runs, or a side page is in front, there are no rows.)
            View::Glance => {
                let rows = board().drive().is_empty() && self.look_page().is_none();
                let choosable = if rows { focus::focus(board(), sys, self.tick_off.shown(self.policy)).choosable() } else { Vec::new() };
                if self.tick_off.turn(back, &choosable, new_turn) {
                    self.open_menu(0);
                }
            }
            View::Menu => self.menu_at = stepped(self.menu_at, back, MENU.len()),
            View::Todos | View::Meetings | View::Agents | View::Add => {
                let count = match self.view {
                    View::Todos => board().todo_rows(),
                    View::Add => board().quick().count() + 1,
                    // The day's agenda comes first, then each meeting written up.
                    View::Meetings => board().meetings().len() + 1,
                    _ => board().agents().len(),
                };
                self.show_actions = false;
                self.at = stepped(self.at, back, count);
            }
            View::Agent => {
                let count = match self.open_needs() {
                    Some(needs) => answers(&needs).len() + 1,
                    None => 2 + board().quick_replies().len(),
                };
                if self.sent.is_none() {
                    self.option = stepped(self.option, back, count);
                }
            }
            View::Output => {
                let last = board().output().len().saturating_sub(BODY_LINES) as u8;
                let now = self.scroll.min(last);
                self.scroll = if back { now.saturating_sub(OUTPUT_STEP) } else { now.saturating_add(OUTPUT_STEP).min(last) };
            }
            // Left either way: nothing here to move on.
            View::Translate | View::Ask => {}
            View::Notices => self.turn_notices(back),
            View::Notice => self.turn_notice(back),
            View::Live => self.rewind_by(back),
        }
    }

    /// Up a level from the page that is open: a second turn past its end was made.
    fn turn_out(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        match self.view {
            // These were opened from the app menu, or by a turn at home.
            View::Menu | View::Todos | View::Meetings | View::Agents => {
                self.show_actions = false;
                self.view = View::Glance;
            }
            View::Agent => {
                self.sent = None;
                self.view = View::Agents;
            }
            View::Translate | View::Ask if self.launched => {
                self.leave(sys, cmds);
                self.view = View::Glance;
            }
            View::Translate => {
                self.leave(sys, cmds);
                self.open_menu(MENU_TRANSLATE);
            }
            View::Ask => self.open_menu(MENU_ASK),
            View::Add => {
                self.at = board().todo_rows().saturating_sub(1) as u8;
                self.view = View::Todos;
            }
            View::Notices => self.open_menu(MENU_NOTICES),
            View::Notice => self.view = View::Notices,
            View::Glance => {
                self.leave_route();
            }
            View::Output | View::Live => {}
        }
    }

    fn press(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        match self.stage() {
            Stage::Listening => {
                self.act(sys, cmds, DashboardActionKind::StopListening, 0, Some(0), 0);
                return;
            }
            Stage::Starting | Stage::Thinking | Stage::Asked => return,
            Stage::Draft => {
                if self.act(sys, cmds, DashboardActionKind::SendDraft, 0, Some(0), 0) {
                    self.say("Sending...");
                }
                return;
            }
            Stage::Idle => {}
        }
        match self.view {
            // With something new from the phone, a press goes straight to it.
            // On the resting dashboard a press ticks off the to-do that is chosen, or has back
            // the one ticked off a moment ago; with neither, it is the app menu.
            // The driving screen a made dashboard led to: back to that.
            View::Glance if self.driving && !board().drive().is_empty() => self.driving = false,
            View::Glance if self.on_made() => {
                let which = self.made_page().unwrap_or(0);
                if !self.press_made(which, sys, cmds) {
                    let _ = cmds.push(ShellCmd::OpenMenu);
                }
            }
            View::Glance => {
                let choosable = focus::focus(board(), sys, self.tick_off.shown(self.policy)).choosable();
                if self.tick_off.press(&choosable, board().todos()) == focus::Pressed::Menu {
                    let _ = cmds.push(ShellCmd::OpenMenu);
                }
            }
            View::Notices | View::Notice => self.press_notice(sys, cmds),
            View::Menu if self.menu_at == MENU_PAUSE => {
                let paused = !pause_words(sys).is_empty();
                let minutes = if paused { 0 } else { PAUSE_MINUTES };
                // The phone answers at once: the top line and this row change, and it says
                // "Listening again" itself. Nothing of the glasses' own is put in the way of that.
                self.act(sys, cmds, DashboardActionKind::Pause, 0, Some(0), minutes);
            }
            View::Menu => {
                self.at = 0;
                self.show_actions = false;
                if self.menu_at == MENU_ASK {
                    self.talk.opened(sys.now_ms);
                }
                self.view = match self.menu_at {
                    MENU_TRANSLATE => View::Translate,
                    MENU_ASK => View::Ask,
                    MENU_NOTICES => {
                        self.open_notices(0);
                        View::Notices
                    }
                    _ => View::Glance,
                };
            }
            View::Todos => {
                let at = self.at as usize;
                let Some(todo) = board().todos().get(at) else {
                    return self.press_own(at - board().todos().len(), sys);
                };
                let mut done = String::<64>::new();
                push_clipped(&mut done, if sys.ble_connected { "Done: " } else { "Done, phone told later: " });
                push_clipped(&mut done, &todo.title);
                let rev = board().todo_rev();
                if self.done(sys, cmds, self.at, rev) {
                    board_mut().drop_todo(at);
                    self.at = self.at.min(board().todos().len().saturating_sub(1) as u8);
                    self.say(&done);
                }
            }
            View::Add => self.add_own(sys),
            View::Meetings if self.at == 0 => {}
            View::Meetings => self.show_actions = !self.show_actions,
            View::Agents => {
                if (self.at as usize) >= board().agents().len() {
                    return;
                }
                let rev = board().agent_rev();
                if self.act(sys, cmds, DashboardActionKind::AgentOpen, self.at, rev, 0) {
                    self.agent = self.at;
                    self.view = View::Agent;
                    self.rest_agent();
                }
            }
            View::Agent => {
                let rev = board().agent_rev();
                if let Some(needs) = self.open_needs() {
                    let answers = answers(&needs);
                    if self.sent.is_some() {
                        self.say("Sent. Waiting for the agent.");
                    } else if let Some(answer) = answers.get(self.option as usize).copied() {
                        if self.needs_age_s < NEEDS_SETTLE_S {
                            self.say("Read it, then press again.");
                        } else if self.act(sys, cmds, DashboardActionKind::AgentApprove, self.agent, rev, needs.tag << 2 | answer) {
                            self.sent = Some(answer);
                        }
                    } else {
                        self.scroll = u8::MAX;
                        self.view = View::Output;
                    }
                } else if self.option == 0 {
                    self.act(sys, cmds, DashboardActionKind::Listen, self.agent, rev, LISTEN_AGENT);
                } else if self.option as usize == 1 + board().quick_replies().len() {
                    // Start at the end: the newest output is what the wearer came for.
                    self.scroll = u8::MAX;
                    self.view = View::Output;
                } else {
                    let choice = self.option - 1;
                    let Some(reply) = board().quick_replies().get(choice as usize) else {
                        return;
                    };
                    let mut sent = String::<64>::new();
                    push_clipped(&mut sent, "Sent: ");
                    push_clipped(&mut sent, reply);
                    if self.act(sys, cmds, DashboardActionKind::AgentReply, self.agent, rev, choice) {
                        self.say(&sent);
                    }
                }
            }
            View::Output => {
                self.option = self.resting_option();
                self.view = View::Agent;
            }
            View::Translate => {
                let on = board().voice() == Voice::Translating;
                self.act(sys, cmds, DashboardActionKind::Translate, 0, Some(0), u8::from(!on));
            }
            View::Ask => {
                self.talk.pressed();
                self.act(sys, cmds, DashboardActionKind::Listen, talk::SPOKEN, Some(0), LISTEN_ASK);
            }
            // Rewound, a press comes back to now; following, it leaves.
            View::Live if self.rewind > 0 => self.rewind = 0,
            View::Live => self.view = View::Glance,
        }
    }

    /// The words to show, given a way to measure how wide text is.
    pub fn compose(&self, sys: &SystemSnapshot, measure: &dyn Fn(&str) -> f32) -> Screen {
        self.words(sys, measure, true)
    }

    /// `compose`; not `all`, without the lines of the Live page, which draws its own.
    fn words(&self, sys: &SystemSnapshot, measure: &dyn Fn(&str) -> f32, all: bool) -> Screen {
        use core::fmt::Write;
        let board = board();
        let mut screen = Screen::default();
        let hint;
        let stage = self.stage();
        let text = |field| board.text(field).unwrap_or("");
        let paused = board.paused(sys.hour as u16 * 60 + sys.minute as u16);

        let following = self.following();
        if stage != Stage::Idle && !following {
            let target = if self.view == View::Ask {
                "ASK"
            } else {
                board.agents().get(self.agent as usize).map_or("AGENT", |a| a.title.as_str())
            };
            push_clipped(&mut screen.header, if stage == Stage::Asked { "" } else { "SPEAK - " });
            push_clipped(&mut screen.header, target);
            match stage {
                Stage::Starting => {
                    wrap(&mut screen.lines, "Starting the microphone...", Tone::Bright, 1, measure);
                    hint = "Turn: cancel";
                }
                Stage::Asked => {
                    wrap(&mut screen.lines, text(FIELD_LAST_QUESTION), Tone::Dim, 2, measure);
                    wrap(&mut screen.lines, "Thinking...", Tone::Bright, 3, measure);
                    hint = "Turn: cancel";
                }
                Stage::Listening => {
                    wrap(&mut screen.lines, "Listening...", Tone::Bright, 1, measure);
                    wrap(&mut screen.lines, "Speak. It sends when you pause.", Tone::Dim, 2, measure);
                    hint = "Press: stop - turn: cancel";
                }
                Stage::Thinking => {
                    wrap(&mut screen.lines, "Writing down what you said...", Tone::Normal, 2, measure);
                    hint = "Turn: cancel";
                }
                _ => {
                    wrap(&mut screen.lines, text(FIELD_DRAFT), Tone::Bright, BODY_LINES, measure);
                    hint = "Press: send - turn: discard";
                }
            }
        } else {
            match self.view {
                View::Glance => {
                    screen.home = true;
                    let mode = text(FIELD_MODE);
                    home::clock_now(sys, &mut screen.header);
                    // Paused, the top line says so after this, in place of the usual word.
                    if !mode.is_empty() || paused.is_none() {
                        push_clipped(&mut screen.header, " - ");
                        push_clipped(&mut screen.header, if mode.is_empty() { "BEACON" } else { mode });
                    }
                    let highlight = text(FIELD_HIGHLIGHT);
                    if !highlight.is_empty() {
                        wrap(&mut screen.lines, highlight, Tone::Normal, 4, measure);
                        wrap(&mut screen.lines, text(FIELD_TALLY), Tone::Dim, BODY_LINES, measure);
                    } else if !board.todos().is_empty() {
                        wrap(&mut screen.lines, text(FIELD_TALLY), Tone::Dim, 1, measure);
                        let shown = screen.lines.len() + 3;
                        for todo in board.todos().iter().take(3) {
                            let mut row = String::<96>::new();
                            push_clipped(&mut row, "- ");
                            push_clipped(&mut row, &todo.title);
                            if !todo.due.is_empty() {
                                push_clipped(&mut row, " - ");
                                push_clipped(&mut row, &todo.due);
                            }
                            let rows = screen.lines.len() + 1;
                            wrap(&mut screen.lines, &row, Tone::Normal, rows.min(shown), measure);
                        }
                        wrap(&mut screen.lines, text(FIELD_NEXT_EVENT), Tone::Dim, BODY_LINES, measure);
                    } else {
                        for field in [FIELD_NEXT_EVENT, FIELD_WEATHER, FIELD_NEXT_REMINDER, FIELD_TALLY] {
                            let rows = screen.lines.len() + 1;
                            wrap(&mut screen.lines, text(field), Tone::Normal, rows, measure);
                        }
                        if screen.lines.is_empty() {
                            let waiting = if sys.ble_connected {
                                "Waiting for Lens on your phone."
                            } else {
                                "Phone not connected. Open Lens."
                            };
                            wrap(&mut screen.lines, waiting, Tone::Dim, 2, measure);
                        }
                    }
                    hint = if board.drive().is_empty() || !text(FIELD_AGENTS).is_empty() { text(FIELD_AGENTS) } else { "Hold the crown for the dashboard" };
                }
                View::Menu => {
                    push_clipped(&mut screen.header, "MORE");
                    let counts = [board.unread(), 0, 0, 0];
                    list(&mut screen.lines, MENU.len(), self.menu_at as usize, measure, |row, out| {
                        let resume = row == MENU_PAUSE as usize && paused.is_some();
                        push_clipped(out, if resume { "Resume listening" } else { MENU[row] });
                        if counts[row] > 0 {
                            let _ = write!(out, " ({})", counts[row]);
                        }
                    });
                    hint = match (self.menu_at == MENU_PAUSE, paused.is_some()) {
                        (false, _) => "Press: open - turn up: home",
                        (true, false) => "Press: keep nothing heard for 30 min",
                        (true, true) => "Press: listen again now",
                    };
                }
                View::Todos => {
                    let _ = write!(screen.header, "TO-DOS - {}", board.todos().len());
                    if !board.stale().1.is_empty() {
                        push_clipped(&mut screen.header, " - not up to date");
                    }
                    fresh::add_words(fresh::About::Todos, &mut screen.header);
                    hint = self.todo_list(&mut screen, measure);
                }
                View::Add => {
                    push_clipped(&mut screen.header, "ADD A TO-DO");
                    list(&mut screen.lines, board.quick().count() + 1, self.at as usize, measure, |row, out| {
                        push_clipped(out, board.quick().nth(row).unwrap_or(LATER));
                    });
                    hint = "Press: add - turn up: back";
                }
                View::Meetings => {
                    let meetings = board.meetings();
                    match (self.at as usize).checked_sub(1).and_then(|at| meetings.get(at)) {
                        None => {
                            // The day: what is still to come, then how many were written up.
                            let day = sides::screen(look::Page::Today, sys, measure);
                            screen.header = day.header;
                            screen.lines = day.lines;
                            hint = match meetings.len() {
                                0 => "No meetings written up yet - turn up: home",
                                1 => "Turn: 1 meeting written up",
                                _ => "Turn: the meetings written up",
                            };
                        }
                        Some(meeting) => {
                            let _ = write!(screen.header, "MEETING {}/{} - ", self.at, meetings.len());
                            push_clipped(&mut screen.header, &meeting.when);
                            wrap(&mut screen.lines, &meeting.title, Tone::Bright, 1, measure);
                            if self.show_actions {
                                let actions = if meeting.actions.is_empty() {
                                    "No action items."
                                } else {
                                    meeting.actions.as_str()
                                };
                                wrap(&mut screen.lines, actions, Tone::Normal, BODY_LINES, measure);
                                hint = "Press: summary - turn: next";
                            } else {
                                wrap(&mut screen.lines, &meeting.summary, Tone::Normal, BODY_LINES, measure);
                                hint = "Press: action items - turn: next";
                            }
                        }
                    }
                }
                View::Agents => {
                    let agents = board.agents();
                    let _ = write!(screen.header, "AGENTS - {}", agents.len());
                    fresh::add_words(fresh::About::Agents, &mut screen.header);
                    if agents.is_empty() {
                        wrap(&mut screen.lines, "No agents running.", Tone::Dim, 1, measure);
                        hint = "Turn up: home";
                    } else {
                        list(&mut screen.lines, agents.len(), self.at as usize, measure, |row, out| {
                            push_clipped(out, &agents[row].title);
                            push_clipped(out, " - ");
                            push_clipped(out, status_words(&agents[row].status));
                        });
                        hint = "Press: open - turn up: home";
                    }
                }
                View::Agent => match board.agents().get(self.agent as usize) {
                    None => {
                        push_clipped(&mut screen.header, "AGENT");
                        wrap(&mut screen.lines, "That agent has gone.", Tone::Dim, 1, measure);
                        hint = "Turn up: agents";
                    }
                    Some(agent) if agent.needs().is_some() => {
                        let needs = agent.needs().unwrap_or(Needs { text: "", answers: 0, tag: 0 });
                        push_clipped(&mut screen.header, &agent.title);
                        push_clipped(&mut screen.header, " - Needs you:");
                        // The very thing being approved, as the agent put it. The words only:
                        // the lens draws a long one smaller, so that all of it shows (see `render`).
                        wrap(&mut screen.lines, needs.text, Tone::Bright, BODY_LINES, measure);
                        if screen.lines.len() == BODY_LINES {
                            let small = |text: &str| measure(text) * NEEDS_SMALL_SIZE as f32 / BODY_SIZE as f32;
                            screen.lines.clear();
                            wrap(&mut screen.lines, needs.text, Tone::Bright, BODY_LINES - 1, &small);
                        }
                        let mut options = String::<96>::new();
                        let (option, sent) = self.chosen();
                        if let Some(sent) = sent {
                            push_clipped(&mut options, "Sent: ");
                            for c in ANSWERS[sent as usize % ANSWERS.len()].chars() {
                                let _ = options.push(c.to_ascii_lowercase());
                            }
                            hint = "Waiting for the agent - turn up: agents";
                        } else {
                            let answers = answers(&needs);
                            for choice in 0..=answers.len() {
                                let label = answers.get(choice).map_or("Output", |answer| ANSWERS[*answer as usize]);
                                if choice > 0 {
                                    push_clipped(&mut options, "  ");
                                }
                                if choice == option as usize {
                                    push_clipped(&mut options, "[");
                                    push_clipped(&mut options, label);
                                    push_clipped(&mut options, "]");
                                } else {
                                    push_clipped(&mut options, label);
                                }
                            }
                            hint = if answers.is_empty() {
                                "Answer it on the desktop - turn up: agents"
                            } else {
                                "Turn: choose - press: send it"
                            };
                        }
                        let _ = screen.lines.push(Line {
                            text: options,
                            tone: Tone::Normal,
                        });
                    }
                    Some(agent) => {
                        push_clipped(&mut screen.header, &agent.title);
                        push_clipped(&mut screen.header, " - ");
                        push_clipped(&mut screen.header, status_words(&agent.status));
                        let reply = if agent.reply.is_empty() {
                            "Reading what it said..."
                        } else {
                            agent.reply.as_str()
                        };
                        wrap(&mut screen.lines, reply, Tone::Normal, BODY_LINES - 1, measure);
                        let mut options = String::<96>::new();
                        let (option, _) = self.chosen();
                        let replies = board.quick_replies();
                        for choice in 0..=replies.len() + 1 {
                            let label = match choice {
                                0 => "Speak",
                                more if more > replies.len() => "Output",
                                _ => replies[choice - 1].as_str(),
                            };
                            if choice > 0 {
                                push_clipped(&mut options, "  ");
                            }
                            if choice == option as usize {
                                push_clipped(&mut options, "[");
                                push_clipped(&mut options, label);
                                push_clipped(&mut options, "]");
                            } else {
                                push_clipped(&mut options, label);
                            }
                        }
                        let _ = screen.lines.push(Line {
                            text: options,
                            tone: Tone::Bright,
                        });
                        hint = "Press: choose - turn up: agents";
                    }
                },
                View::Output => {
                    let rows = board.output();
                    let title = board.agents().get(self.agent as usize).map_or("AGENT", |agent| agent.title.as_str());
                    push_clipped(&mut screen.header, title);
                    if rows.is_empty() {
                        wrap(&mut screen.lines, "Reading its window...", Tone::Dim, 1, measure);
                    } else {
                        let first = (self.scroll as usize).min(rows.len().saturating_sub(BODY_LINES));
                        let end = rows.len().min(first + BODY_LINES);
                        let _ = write!(screen.header, " - lines {}-{} of {}", first + 1, end, rows.len());
                        for row in &rows[first..end] {
                            let mut text = String::<96>::new();
                            fit(&mut text, row, measure);
                            let _ = screen.lines.push(Line { text, tone: Tone::Normal });
                        }
                    }
                    hint = "Turn: scroll - press: back";
                }
                View::Translate => {
                    let on = board.voice() == Voice::Translating;
                    push_clipped(
                        &mut screen.header,
                        if on { "TRANSLATE - listening" } else { "TRANSLATE - off" },
                    );
                    let english = text(FIELD_TRANSLATION);
                    let (draft, heard, steady) = board.interim();
                    if english.is_empty() && (heard == 0 || text(FIELD_HEARD).is_empty()) {
                        let idle = if on {
                            "Waiting for speech..."
                        } else {
                            "Turns speech the glasses hear into English."
                        };
                        wrap(&mut screen.lines, idle, Tone::Dim, 2, measure);
                    } else {
                        // Bright once it is finished. What is being said goes on beneath the last
                        // translation until its own takes that one's place.
                        let tone = if draft == 0 { Tone::Bright } else { Tone::Normal };
                        wrap(&mut screen.lines, english, tone, 4, measure);
                        // Always from the same line, so that nothing moves when a translation
                        // comes: only one of three lines or more pushes it down.
                        while steady && screen.lines.len() < 2 {
                            let _ = screen.lines.push(Line { text: String::new(), tone });
                        }
                        // A whole sentence waiting for its translation stands out a little.
                        let tone = if heard == 2 { Tone::Normal } else { Tone::Dim };
                        wrap(&mut screen.lines, text(FIELD_HEARD), tone, BODY_LINES, measure);
                    }
                    hint = match (on, self.launched) {
                        (true, false) => "Press: stop - turn: menu",
                        (false, false) => "Press: start - turn: menu",
                        (true, true) => "Press: stop - turn: home",
                        (false, true) => "Press: start - turn: home",
                    };
                }
                View::Notices | View::Notice => {
                    hint = self.compose_notices(&mut screen, sys.hour as u16 * 60 + sys.minute as u16, measure);
                }
                View::Live => {
                    push_clipped(&mut screen.header, "LIVE");
                    if self.rewind > 0 {
                        push_clipped(&mut screen.header, " - REWIND ");
                        live::span_words(self.rewound_s(), &mut screen.header);
                    }
                    if let (Some((_, until)), 0) = (paused, self.rewind) {
                        wrap(&mut screen.lines, "Listening is paused.", Tone::Bright, 1, measure);
                        let mut words = String::<96>::new();
                        push_clipped(&mut words, "Nothing heard is kept or sent until ");
                        home::clock_words(until, true, &mut words);
                        push_clipped(&mut words, ". Resume from the menu.");
                        wrap(&mut screen.lines, &words, Tone::Dim, 3, measure);
                        hint = if board.live().is_empty() { "Press: home" } else { "Turn up: rewind 15 s - press: home" };
                    } else if board.live().is_empty() {
                        wrap(&mut screen.lines, "Nothing heard yet.", Tone::Normal, 1, measure);
                        let idle = "What the glasses hear shows here, and cards as they come up.";
                        wrap(&mut screen.lines, idle, Tone::Dim, 3, measure);
                        hint = "Press: home";
                    } else {
                        // The words only: the lens draws this page itself (see `live::draw`).
                        let lines = if all { self.live_lines() } else { &[] };
                        let rows = live::rows(lines, measure, measure, TEXT_WIDTH, TEXT_WIDTH);
                        for row in rows.iter().skip(rows.len().saturating_sub(BODY_LINES)) {
                            let mut text = String::<96>::new();
                            if row.first {
                                push_clipped(&mut text, live::mark_words(row.kind));
                            }
                            push_clipped(&mut text, &row.text);
                            let tone = if row.kind == LiveKind::Heard { Tone::Dim } else { Tone::Bright };
                            let _ = screen.lines.push(Line { text, tone });
                        }
                        hint = if self.rewind > 0 {
                            "Turn: 15 s steps - press: back to live"
                        } else {
                            "Turn up: rewind 15 s - press: home"
                        };
                    }
                }
                View::Ask => {
                    push_clipped(&mut screen.header, if following { "ASK - LISTENING" } else { "ASK" });
                    let answer = text(FIELD_LAST_ANSWER);
                    // Why it did not work is not left to the small bottom line.
                    if stage == Stage::Idle && !text(FIELD_STATUS).is_empty() {
                        wrap(&mut screen.lines, text(FIELD_STATUS), Tone::Bright, 3, measure);
                    } else if answer.is_empty() {
                        let idle = "Ask a question out loud.";
                        wrap(&mut screen.lines, idle, Tone::Dim, 2, measure);
                    } else {
                        wrap(&mut screen.lines, text(FIELD_LAST_QUESTION), Tone::Dim, 1, measure);
                        wrap(&mut screen.lines, answer, Tone::Normal, BODY_LINES, measure);
                    }
                    hint = if following {
                        "Listening for more - turn: stop"
                    } else if self.talk.going() {
                        "Press: speak - hold: new topic"
                    } else if self.launched {
                        "Press: speak - turn: home"
                    } else {
                        "Press: speak - turn: menu"
                    };
                }
            }
        }

        // The bottom line: that a second turn leaves, for as long as it would; then the glasses'
        // own message, then the phone's, then what a press does.
        let status = if self.view == View::Ask && (stage == Stage::Idle || following) { "" } else { text(FIELD_STATUS) };
        let footer = if let Some(ask) = self.edge.hint() {
            ask
        } else if !self.flash.is_empty() {
            self.flash.as_str()
        } else if !status.is_empty() {
            status
        } else {
            hint
        };
        fit(&mut screen.footer, footer, measure);
        screen.timer = timer_words();
        // Every page says so while the phone is keeping nothing it hears.
        if let Some((left, _)) = paused {
            let mut words = String::<24>::new();
            let _ = write!(words, "{}PAUSED {}m", if screen.header.is_empty() { "" } else { " - " }, left);
            while screen.header.len() + words.len() > screen.header.capacity() {
                screen.header.pop();
            }
            let _ = screen.header.push_str(&words);
        }
        screen
    }
}

fn stepped(at: u8, back: bool, count: usize) -> u8 {
    if back {
        at.saturating_sub(1)
    } else {
        (at as usize + 1).min(count.saturating_sub(1)) as u8
    }
}

/// The time by the glasses' clock in seconds from the start of 2020, 0 while it is not known.
fn clock_s(sys: &SystemSnapshot) -> u32 {
    let time = ClockSync { year: sys.year, month: sys.month, day: sys.day, weekday: 0, hour: sys.hour, minute: sys.minute, second: sys.second };
    if sys.clock_known { seconds(&time).map_or(0, |count| count.saturating_sub(YEAR_2020)) } else { 0 }
}

fn status_words(status: &str) -> &str {
    match status {
        "blocked" => "needs you",
        "" => "idle",
        other => other,
    }
}

/// Append as much of `text` as fits, never splitting a character.
fn push_clipped<const N: usize>(out: &mut String<N>, text: &str) {
    for character in text.chars() {
        if out.push(character).is_err() {
            break;
        }
    }
}

/// Whether `text` is no wider than `width`. `about` is how wide it is by the sum of its parts, which
/// is right but for rounding: all of it is measured only when that is too close to tell.
fn fits(text: &str, about: f32, width: f32, measure: &dyn Fn(&str) -> f32) -> bool {
    if (about - width).abs() < 1.0 { measure(text) <= width } else { about < width }
}

fn letter_width(letter: char, measure: &dyn Fn(&str) -> f32) -> f32 {
    measure(letter.encode_utf8(&mut [0; 4]))
}

/// Shorten `out` until it and "..." fit `width` and the buffer, then add the "...".
fn end_with_dots<const N: usize>(out: &mut String<N>, width: f32, measure: &dyn Fn(&str) -> f32) {
    let width = width - measure("...");
    let mut about = measure(out);
    while !out.is_empty() && (out.len() + 3 > N || !fits(out, about, width, measure)) {
        about -= out.pop().map_or(0.0, |letter| letter_width(letter, measure));
    }
    while out.ends_with(' ') {
        out.pop();
    }
    let _ = out.push_str("...");
}

/// Copy one line of `text` into `out`, ending with "..." if it is wider than the screen.
fn fit<const N: usize>(out: &mut String<N>, text: &str, measure: &dyn Fn(&str) -> f32) {
    out.clear();
    let mut about = 0.0;
    for character in text.chars() {
        if character == '\n' {
            break;
        }
        about += letter_width(character, measure);
        if out.push(character).is_err() || !fits(out, about, TEXT_WIDTH, measure) {
            end_with_dots(out, TEXT_WIDTH, measure);
            break;
        }
    }
}

/// Add `text` to `lines`, broken at spaces to the width of the screen, until there are `limit`
/// lines in all. Text that does not fit ends with "...".
fn wrap(
    lines: &mut Vec<Line, BODY_LINES>,
    text: &str,
    tone: Tone,
    limit: usize,
    measure: &dyn Fn(&str) -> f32,
) {
    let limit = limit.min(BODY_LINES);
    let mut current = String::<96>::new();
    // How wide `current` is.
    let mut wide = 0.0;
    for word in text.split([' ', '\n']).filter(|word| !word.is_empty()) {
        if lines.len() >= limit {
            return;
        }
        if current.is_empty() {
            // A single word wider than the screen is cut to fit.
            fit(&mut current, word, measure);
            wide = measure(&current);
            continue;
        }
        let len = current.len();
        if len + 1 + word.len() <= 92 {
            let _ = current.push(' ');
            let _ = current.push_str(word);
            let about = wide + measure(" ") + measure(word);
            if fits(&current, about, TEXT_WIDTH, measure) {
                wide = about;
                continue;
            }
            current.truncate(len);
        }
        // `word` belongs on the next line. If there is no next line, show that the text goes on.
        if lines.len() + 1 >= limit {
            end_with_dots(&mut current, TEXT_WIDTH, measure);
            let _ = lines.push(Line { text: current, tone });
            return;
        }
        let _ = lines.push(Line {
            text: current.clone(),
            tone,
        });
        fit(&mut current, word, measure);
        wide = measure(&current);
    }
    if !current.is_empty() && lines.len() < limit {
        let _ = lines.push(Line { text: current, tone });
    }
}

/// Add the rows of a list around the selected one, which is marked and bright.
fn list(
    lines: &mut Vec<Line, BODY_LINES>,
    count: usize,
    selected: usize,
    measure: &dyn Fn(&str) -> f32,
    row_text: impl Fn(usize, &mut String<96>),
) {
    list_rows(lines, count, selected, measure, &row_text);
}

fn list_rows(lines: &mut Vec<Line, BODY_LINES>, count: usize, selected: usize, measure: &dyn Fn(&str) -> f32, row_text: &dyn Fn(usize, &mut String<96>)) {
    let selected = selected.min(count.saturating_sub(1));
    let first = selected
        .saturating_sub(BODY_LINES / 2)
        .min(count.saturating_sub(BODY_LINES));
    for row in first..count.min(first + BODY_LINES) {
        let mut whole = String::<96>::new();
        push_clipped(&mut whole, if row == selected { "> " } else { "  " });
        row_text(row, &mut whole);
        let mut text = String::<96>::new();
        fit(&mut text, &whole, measure);
        let tone = if row == selected { Tone::Bright } else { Tone::Normal };
        let _ = lines.push(Line { text, tone });
    }
}

impl DashboardApp {
    /// From the driving screen back to the dashboard, with the route going on. False when it is not in front.
    fn leave_route(&mut self) -> bool {
        let there = self.drives() && !self.on_made();
        if there {
            self.driving = false;
            if !self.on_made() {
                board_mut().put_aside();
            }
        }
        there
    }

    /// The driving screen is in front.
    pub fn drives(&self) -> bool {
        self.view == View::Glance && !board().drive().is_empty()
    }
}

impl IoLocalApp for DashboardApp {
    fn id(&self) -> AppId {
        AppId::Dashboard
    }

    fn capabilities(&self) -> AppCapabilities {
        // Only with "Look around" on, and only on the resting dashboard, is the head followed;
        // frames are drawn one after another only while the view is away from home.
        // And while something on the page is on its way (the clock, a fill, a pulse).
        let looking = self.look_live();
        AppCapabilities {
            uses_imu_spatial: looking,
            // And for the three seconds a to-do that was ticked off can be had back.
            continuous_render: (looking && self.look.sliding()) || self.moves.wants_frames() || (self.tick_off.ticked().is_some() && !self.on_made()),
            ..AppCapabilities::default()
        }
    }

    fn stays_awake(&self) -> bool {
        let board = board();
        // On the Live page the display stays on while people are talking, as for a translation.
        let following = self.view == View::Live && self.live_quiet_s < LIVE_AWAKE_S;
        // And while a dashboard is being made on the phone, for as long as it is shown here.
        !board.drive().is_empty() || board.voice() != Voice::Idle || self.stage() != Stage::Idle || self.talk.reading() || following || made::previewing()
    }

    fn go_home(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) -> bool {
        if core::mem::take(&mut self.driving) && self.view == View::Glance && !board().drive().is_empty() && made::is_home() {
            return true;
        }
        if self.view == View::Glance && self.stage() == Stage::Idle {
            return false;
        }
        self.leave(sys, cmds);
        self.flash.clear();
        self.edge.cancel();
        self.at = 0;
        self.show_actions = false;
        self.view = View::Glance;
        true
    }

    fn held(&mut self) -> bool {
        match self.hold_use() {
            HoldUse::NewTopic => self.talk.held(self.now_ms),
            HoldUse::ClearAll => self.clear_notices(),
            _ => self.leave_route(),
        }
    }

    fn hold_use(&self) -> HoldUse {
        match self.view {
            View::Ask if self.talk.going() && (self.stage() == Stage::Idle || self.following()) => HoldUse::NewTopic,
            View::Notices if !board().notices().is_empty() => HoldUse::ClearAll,
            // The driving screen lies over the dashboard's first one.
            View::Glance if !self.drives() || self.on_made() => HoldUse::Sleep,
            _ => HoldUse::FirstScreen,
        }
    }

    /// What only opens, closes or moves something here can be taken back; so can ticking off a
    /// to-do on the resting dashboard, which the phone hears of only after three seconds. What
    /// the phone acts on stays: a question or a translation begun, a draft sent, a to-do done
    /// in the list, an answer to an agent, a pause.
    fn press_stays(&self, _sys: &SystemSnapshot) -> bool {
        if self.stage() != Stage::Idle {
            return true;
        }
        match self.view {
            View::Menu => self.menu_at == MENU_PAUSE,
            View::Todos | View::Add | View::Translate | View::Ask => true,
            View::Agent => {
                let output = match self.open_needs() {
                    Some(needs) => answers(&needs).len(),
                    None => 1 + board().quick_replies().len(),
                };
                self.needs_changed() || self.sent.is_some() || self.option as usize != output
            }
            // Opening one and going back; its buttons are pressed on the phone, and one that is
            // removed, or all of them, do not come back.
            View::Notice => self.reading.acts(),
            View::Notices => self.reading.clears(),
            View::Glance | View::Meetings | View::Agents | View::Output | View::Live => false,
        }
    }

    /// Two taps mark the moment wherever one tap does nothing: on every page of the dashboard,
    /// but not while the phone is listening for a question, translating or holding a draft.
    fn takes_mark(&self) -> bool {
        board().voice() == Voice::Idle && self.stage() == Stage::Idle
    }

    fn undo_press(&mut self) {
        let before = core::mem::take(&mut self.before);
        if self.view == View::Notices && !matches!(before.view, View::Notices | View::Notice) {
            board_mut().unread_again(before.unread);
        }
        self.view = before.view;
        self.menu_at = before.menu_at;
        self.at = before.at;
        self.agent = before.agent;
        self.option = before.option;
        self.scroll = before.scroll;
        self.show_actions = before.show_actions;
        self.rewind = before.rewind;
        self.needs_seen = before.needs_seen;
        self.needs_shown = before.needs_shown;
        self.needs_age_s = before.needs_age_s;
        self.sent = before.sent;
        self.reading = before.reading;
        self.tick_off = before.tick_off;
        self.made_at = before.made_at;
        self.driving = before.driving;
    }

    fn on_enter(&mut self, sys: &SystemSnapshot) {
        // Always start on the dashboard, with whatever the phone last said, and ask for the rest:
        // unless the app menu asked for one of the views.
        *self = Self::new();
        self.edge.entered(sys.now_ms);
        self.policy = sys.motion;
        self.moves.wake();
        self.view = match sys.launch_view {
            Some(DashboardView::Todos) => View::Todos,
            Some(DashboardView::Live) => View::Live,
            Some(DashboardView::Agents) if sys.agents => View::Agents,
            Some(DashboardView::Day) => View::Meetings,
            Some(DashboardView::Ask) => View::Ask,
            Some(DashboardView::Translate) => View::Translate,
            // Agents with none to show, too.
            Some(DashboardView::Agents | DashboardView::Notice(_)) | None => View::Glance,
        };
        if let Some(DashboardView::Notice(banner)) = sys.launch_view {
            self.open_banner(banner);
        }
        self.launched = sys.launch_view.is_some();
        if self.view == View::Ask {
            self.talk.opened(sys.now_ms);
        }
        // A view opened from the app menu has what the resting dashboard had a moment ago:
        // asking for it all again would have the lists change under the wearer's first press.
        self.refresh_due = sys.launch_view.is_none();
        // Lines that came while the app was shut are not people talking now.
        self.live_seen = board().live_count();
    }

    fn on_input(
        &mut self,
        input: AppInput,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        if matches!(input, AppInput::CrownRotate(_) | AppInput::CrownPress) {
            // What the last press said is old news once the wearer does something else.
            self.flash.clear();
            self.sync_needs();
            if self.sync_notices() && input == AppInput::CrownPress {
                // Meant for what was there a moment ago.
                self.keep_before();
                return;
            }
        }
        if input == AppInput::CrownPress {
            self.edge.cancel();
            self.keep_before();
        }
        match input {
            AppInput::ImuMotion { yaw_deg, pitch_deg, yaw_rate_dps, pitch_rate_dps, .. } if self.look_on => {
                self.look.motion(yaw_deg, pitch_deg, yaw_rate_dps, pitch_rate_dps);
            }
            AppInput::CrownRotate(steps) if steps != 0 => self.turn(steps, sys, cmds),
            // A press on a side page opens what it shows.
            AppInput::CrownPress if self.open_side() => {}
            AppInput::CrownPress => self.press(sys, cmds),
            // A tap on the temple is felt as a jolt, and pressing the crown jolts the glasses too:
            // it used to stop a translation a second after the press that started it. So while
            // the phone is listening, translating or holding something said, a tap does nothing.
            AppInput::TempleTap if board().voice() != Voice::Idle || self.stage() != Stage::Idle => {}
            AppInput::TempleTap => {
                self.leave(sys, cmds);
                self.flash.clear();
                let _ = cmds.push(ShellCmd::CloseApp);
            }
            _ => {}
        }
    }

    fn tick(
        &mut self,
        dt_s: f32,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        cmds: &mut ShellCmdQueue,
    ) {
        self.seen = (if sys.clock_known { sys.hour } else { u8::MAX }, sys.minute, sys.ble_connected);
        self.now_ms = sys.now_ms;
        self.edge.tick(sys.now_ms);
        self.night = sys.night() && self.drives();
        // What the resting dashboard shows, for `state_hash`: it is drawn again when that
        // changes, not whenever the phone says something that is not on it.
        self.policy = sys.motion;
        // A to-do ticked off on the resting dashboard: once it can no longer be had back the
        // phone is told, with the row it has in the list as the list is now.
        if self.tick_off.tick(dt_s) {
            // With no phone there no list is on its way: what is here is what there is.
            match self.tick_off.settle(board().todos(), if sys.ble_connected { board().todo_rev() } else { Some(0) }) {
                focus::Settled::Send { index, rev } => {
                    if self.done(sys, cmds, index, Some(rev)) {
                        board_mut().drop_todo(index as usize);
                    }
                    self.tick_off.settled();
                }
                focus::Settled::Gone => self.tick_off.settled(),
                focus::Settled::Wait => {}
            }
        }
        if self.view != View::Glance {
            self.tick_off = focus::TickOff::new();
        }
        board_mut().age_notices();
        self.made_at.tick(dt_s);
        if board().drive().is_empty() {
            self.driving = false;
        }
        let on_made = self.on_made();
        self.made_mark = on_made.then(|| self.mark_made(sys));
        let home = (self.view == View::Glance && !on_made).then(|| focus::focus(board(), sys, self.tick_off.shown(self.policy)));
        self.home_mark = home.as_ref().map(|home| {
            let mut mark = StateHasher::new();
            home.mark(&mut mark);
            mark.finish()
        });
        // What moves: the clock, the marker and the fills on the resting dashboard, the mark
        // at the edge for a new card, the arrow for a new turn, the bars for speech heard.
        let driving = !board().drive().is_empty();
        let resting = home.as_ref().filter(|_| !driving);
        // A made page has nothing that moves by itself; its microphone sign holds still.
        let speech = if on_made { 0 } else { sys.speech_level };
        let card = if self.look_pages[1] == Some(look::Page::Card) { board().live_count().max(1) } else { 0 };
        let turn = if driving && self.view == View::Glance && !on_made { turn_mark(board().drive()) } else { 0 };
        let arrow = if turn != 0 { walking_arrow(board().drive(), sys) } else { None };
        self.moves.tick(dt_s, resting, card, turn, speech, arrow, self.policy);
        if self.look_on && !sys.look_around {
            // Switched off from the phone, perhaps with a side page in front: back to home.
            self.look = look::LookAround::new();
        }
        self.look_on = sys.look_around;
        self.look.set_at_once(self.policy == MotionPolicy::Reduced);
        if self.look_on {
            // What is beside home is chosen while home is in front, and kept while it is not:
            // a page being read is not swapped for another.
            if self.look.page() == 0 && self.look.at() == 0.0 {
                self.look_pages = look::neighbours(&sides::context(sys));
                for (at, which) in [(0, 1), (1, 2)] {
                    if on_made && made::has_page(which) {
                        self.look_pages[at] = Some(look::Page::Made);
                    }
                }
            }
            let sides = self.look_sides();
            self.look.tick(dt_s, !self.look_live() || sys.hold_still, sides);
        }
        if self.flash_left_s > 0.0 {
            self.flash_left_s -= dt_s;
            if self.flash_left_s <= 0.0 {
                self.flash.clear();
            }
        }
        let count = board().live_count();
        if count != self.live_seen {
            self.live_seen = count;
            self.live_quiet_s = 0.0;
        } else if self.live_quiet_s < LIVE_AWAKE_S {
            self.live_quiet_s += dt_s;
        }
        // Ask listens by itself once it is open, and after an answer that has been read.
        let shown = (self.view == View::Ask).then(|| (board().reply() == Reply::Come, board().text(FIELD_LAST_ANSWER).unwrap_or("").len()));
        if let Some(how) = self.talk.tick(sys.now_ms, shown, self.stage() == Stage::Idle || self.following()) {
            self.act(sys, cmds, DashboardActionKind::Listen, how, Some(0), LISTEN_ASK);
        }
        self.sync_needs();
        self.sync_notices();
        if self.needs_age_s < NEEDS_SETTLE_S {
            self.needs_age_s += dt_s;
        }
        if self.rewind > 0 {
            self.rewind_idle_s += dt_s;
            if self.rewind_idle_s >= REWIND_IDLE_S || self.view != View::Live {
                self.rewind = 0;
            }
        }
        if self.refresh_due && sys.ble_connected {
            let refresh = DashboardAction {
                kind: DashboardActionKind::Refresh,
                index: 0,
                rev: 0,
                arg: 0,
            };
            if cmds.push(ShellCmd::SendDashboardAction(refresh)).is_ok() {
                self.refresh_due = false;
            }
        }
    }

    fn state_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u8(self.view as u8);
        hasher.write_u8(self.menu_at);
        hasher.write_u8(self.at);
        hasher.write_u8(self.agent);
        hasher.write_u8(self.option);
        hasher.write_u8(self.scroll);
        hasher.write_u8(self.talk.mark());
        hasher.write_bool(self.show_actions);
        hasher.write_u8(self.rewind);
        hasher.write_u8(self.sent.map_or(u8::MAX, |answer| answer));
        self.reading.mark(hasher);
        hasher.write_str(&self.flash);
        hasher.write_bool(self.edge.hint().is_some());
        hasher.write_bool(self.night);
        hasher.write_u8(self.seen.0);
        hasher.write_u8(self.seen.1);
        hasher.write_bool(self.seen.2);
        if let Some(mark) = self.made_mark {
            hasher.write_u64(mark);
            self.made_at.mark(hasher);
        }
        match self.home_mark {
            _ if self.made_mark.is_some() && (self.look_px() == 0.0 || self.look_page().is_none_or(|page| page == look::Page::Made)) => {}
            // The resting dashboard, with nothing beside it in view: only what is on it.
            Some(mark) if self.view == View::Glance && board().drive().is_empty() && self.look_px() == 0.0 => {
                hasher.write_u64(mark);
                self.tick_off.mark(hasher);
                // The listening mark, only while speech is heard: nothing is written otherwise.
                if let Some(bars) = self.moves.bars(self.policy) {
                    hasher.write_bytes(&bars);
                }
            }
            _ => {
                hasher.write_u32(board().revision());
                fresh::mark(hasher);
                // A timer counting down redraws the screen each second.
                hasher.write_u32(board().timer(uptime_ms()).map_or(u32::MAX, |(left, _, _)| left));
                // The walking arrow: once for each turn it makes, not for each new heading.
                hasher.write_i32(self.moves.arrow_mark().unwrap_or(i32::MAX));
            }
        }
        if self.look_live() {
            // The view, to the pixel; what is beside home; and whether either edge names it.
            hasher.write_u32(self.look_px() as i32 as u32);
            let sides = self.look_sides();
            for (at, side) in [(0usize, -1i8), (1, 1)] {
                hasher.write_u8(self.look_pages[at].map_or(u8::MAX, |page| page as u8));
                hasher.write_bool(self.look.hint(side, sides));
            }
        }
    }

    fn render<B: RenderBackend>(
        &mut self,
        painter: &mut StereoPainter<'_, B>,
        sys: &SystemSnapshot,
        _anim: &mut DefaultAnimBank,
        _hits: &mut HitTable<32>,
    ) {
        if self.on_made() {
            self.moves.drew(self.policy);
            self.draw_made(painter, sys);
            return;
        }
        if self.view == View::Glance && self.stage() == Stage::Idle && board().drive().is_empty() {
            // Home is drawn from `focus`: the words `compose` would find for it are not drawn.
            self.moves.drew(self.policy);
            self.draw_strip(painter, sys);
            return;
        }
        let screen = {
            let measure = |text: &str| painter.measure_text(text, BODY_SIZE).0;
            self.words(sys, &measure, false)
        };
        self.moves.drew(self.policy);
        if screen.home {
            let moves = self.moves.frame(self.policy);
            painter.with_opacity(map::dim(sys), |painter| draw_drive(painter, &screen, moves.turn, moves.arrow, sys.ble_connected));
            return;
        }
        // Every other screen wears the same frame: a dim title with the time across from it, a
        // hairline, the words, another hairline and a dim line saying what the crown does.
        let mut clock = String::<8>::new();
        home::clock_now(sys, &mut clock);
        painter.draw_text(&clock, TEXT_X + TEXT_WIDTH, HEADER_Y, SMALL_SIZE, luma::DIM, 255, TextAlign::Right);
        painter.stroke_line(TEXT_X, RULE_TOP_Y, TEXT_X + TEXT_WIDTH, RULE_TOP_Y, 1.0, false, luma::SUBTLE, 255);
        painter.stroke_line(TEXT_X, RULE_BOTTOM_Y, TEXT_X + TEXT_WIDTH, RULE_BOTTOM_Y, 1.0, false, luma::SUBTLE, 255);
        let footer = if self.following() { luma::BRIGHT } else { luma::DIM };
        painter.draw_text(&screen.footer, TEXT_X, FOOTER_Y, SMALL_SIZE, footer, 255, TextAlign::Left);
        // A timer counts down beside the clock, bright. The title makes room for it if it must.
        let mut room = TEXT_WIDTH;
        if !screen.timer.is_empty() {
            let x = TEXT_X + TEXT_WIDTH - painter.measure_text(&clock, SMALL_SIZE).0 - 14.0;
            painter.draw_text(&screen.timer, x, HEADER_Y, SMALL_SIZE, luma::BRIGHT, 255, TextAlign::Right);
            room = x - painter.measure_text(&screen.timer, SMALL_SIZE).0 - 12.0 - TEXT_X;
        }
        // "PAUSED 29m" ends the top line of every page, and is the one bright thing on it.
        let paused = pause_words(sys);
        if self.view == View::Live && !board().live().is_empty() && (paused.is_empty() || self.rewind > 0) {
            live::draw(painter, self.live_lines(), self.rewound_s(), &paused);
            return;
        }
        let title = match screen.header.strip_suffix(paused.as_str()) {
            Some(title) if !paused.is_empty() => title.strip_suffix(" - ").unwrap_or(title),
            _ => screen.header.as_str(),
        };
        let paused_w = if paused.is_empty() { 0.0 } else { painter.measure_text(&paused, SMALL_SIZE).0 + 12.0 };
        let title = if screen.timer.is_empty() {
            let mut whole = String::<96>::new();
            push_clipped(&mut whole, title);
            whole
        } else {
            fitted(painter, title, SMALL_SIZE, room - paused_w)
        };
        let title = title.as_str();
        painter.draw_text(title, TEXT_X, HEADER_Y, SMALL_SIZE, luma::DIM, 255, TextAlign::Left);
        if !paused.is_empty() && title.len() < screen.header.len() {
            let x = if title.is_empty() { TEXT_X } else { TEXT_X + painter.measure_text(title, SMALL_SIZE).0 + 12.0 };
            painter.draw_text(&paused, x, HEADER_Y, SMALL_SIZE, luma::BRIGHT, 255, TextAlign::Left);
        }
        if let (View::Agent, Stage::Idle, Some(needs)) = (self.view, self.stage(), self.open_needs()) {
            let mut rows: Vec<Line, BODY_LINES> = Vec::new();
            {
                let measure = |text: &str| painter.measure_text(text, BODY_SIZE).0;
                wrap(&mut rows, needs.text, Tone::Bright, BODY_LINES, &measure);
            }
            if rows.len() == BODY_LINES {
                rows.clear();
                {
                    let measure = |text: &str| painter.measure_text(text, NEEDS_SMALL_SIZE).0;
                    wrap(&mut rows, needs.text, Tone::Bright, BODY_LINES, &measure);
                }
                for (row, line) in rows.iter().enumerate() {
                    let y = BODY_Y - 4.0 + row as f32 * NEEDS_SMALL_STEP;
                    painter.draw_text(&line.text, TEXT_X, y, NEEDS_SMALL_SIZE, luma::BRIGHT, 255, TextAlign::Left);
                }
                // The answers stay where they always are, on the last line.
                if let Some(options) = screen.lines.last() {
                    let y = BODY_Y + (BODY_LINES - 1) as f32 * LINE_HEIGHT;
                    painter.draw_text(&options.text, TEXT_X, y, BODY_SIZE, luma::TEXT, 255, TextAlign::Left);
                }
                return;
            }
        }
        for (row, line) in screen.lines.iter().enumerate() {
            let tone = match line.tone {
                Tone::Normal => luma::TEXT,
                Tone::Bright => luma::BRIGHT,
                Tone::Dim => luma::DIM,
            };
            let y = BODY_Y + row as f32 * LINE_HEIGHT;
            // The selected row of a list is boxed, not marked with an arrow.
            let (text, x) = match line.text.strip_prefix("> ") {
                Some(text) => {
                    let frame = RectF::from_min_max(TEXT_X - 8.0, y - 12.0, TEXT_X + TEXT_WIDTH + 8.0, y + 12.0);
                    painter.stroke_rect(frame, 6.0, 1.5, luma::BRIGHT, 255);
                    (text, TEXT_X + 4.0)
                }
                None => match line.text.strip_prefix("  ") {
                    Some(text) => (text, TEXT_X + 4.0),
                    None => (line.text.as_str(), TEXT_X),
                },
            };
            painter.draw_text(text, x, y, BODY_SIZE, tone, 255, TextAlign::Left);
        }
    }
}

/// What to draw beside the temperature, read from the words the phone's weather service uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Sun,
    Moon,
    PartCloud,
    Cloud,
    Rain,
    Snow,
    Storm,
    Fog,
}

impl Sky {
    pub fn of(words: &str, hour: u8) -> Self {
        let mut lower = String::<96>::new();
        for c in words.chars() {
            let _ = lower.push(c.to_ascii_lowercase());
        }
        // By bytes: the same answer as `str::contains` for these words, without core's
        // string searcher (2 KB) in the image.
        let has = |part: &str| lower.as_bytes().windows(part.len()).any(|at| at == part.as_bytes());
        if has("thunder") || has("storm") || has("hurricane") {
            Sky::Storm
        } else if has("snow") || has("sleet") || has("flurr") || has("blizzard") || has("hail") || has("wintry") {
            Sky::Snow
        } else if has("rain") || has("drizzle") || has("shower") {
            Sky::Rain
        } else if has("fog") || has("haze") || has("smok") || has("mist") || has("dust") {
            Sky::Fog
        } else if has("partly") || has("mostly clear") || has("mostly sunny") {
            Sky::PartCloud
        } else if has("cloud") || has("overcast") || has("breezy") || has("wind") {
            Sky::Cloud
        } else if !(6..19).contains(&hour) {
            Sky::Moon
        } else {
            Sky::Sun
        }
    }
}

/// `text`, cut short with dots if it is wider than `width` at this size.
fn fitted<B: RenderBackend>(painter: &StereoPainter<'_, B>, text: &str, size: u8, width: f32) -> String<96> {
    let mut out = String::<96>::new();
    push_clipped(&mut out, text);
    if painter.measure_text(&out, size).0 <= width {
        return out;
    }
    while out.pop().is_some() {
        let mut dotted = out.clone();
        let _ = dotted.push_str("...");
        if painter.measure_text(&dotted, size).0 <= width {
            return dotted;
        }
    }
    out
}

/// Map pixels to a 5 m step: the panel shows about a kilometre across.
const MAP_SCALE: f32 = 1.2;

/// A number that changes when the turn ahead does (its arrow or its words): never 0.
fn turn_mark(nav: &str) -> u32 {
    let mut parts = nav.split('\u{1f}');
    let instruction = parts.nth(1).unwrap_or("");
    let turn = parts.nth(3).unwrap_or("");
    let mut mark = StateHasher::new();
    mark.write_str(instruction);
    mark.write_str(turn);
    (mark.finish() as u32).max(1)
}

/// While walking a route: the way to go, in degrees to the right of where the head faces.
///
/// The phone adds a seventh part to the route's words only while the wearer is on foot: the
/// bearing along the route from where they are, whole degrees from true north. The compass
/// gives the way the head faces. The arrow is theirs only when both can be believed: the
/// compass set up, read in the last three seconds, and counting from true north as the phone
/// does. In a car, at the destination, or without such a heading there is none, and the turn's
/// own arrow is drawn as it always was.
fn walking_arrow(nav: &str, sys: &SystemSnapshot) -> Option<f32> {
    let mut parts = nav.split('\u{1f}');
    let turn = parts.nth(5)?;
    let bearing = parts.next()?;
    if turn == "arrive" || bearing.is_empty() || bearing.len() > 3 || !bearing.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let bearing: u16 = bearing.parse().ok().filter(|deg| *deg < 360)?;
    let heading = sys.compass_deg.filter(|_| sys.compass_true)?;
    Some(focus::wrap_180(f32::from(bearing) - f32::from(heading)))
}

/// The walking arrow: a ring, and in it an arrow turned `deg` to the right of straight up.
fn draw_walking_arrow<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, x: f32, y: f32, deg: f32) {
    let (sin, cos) = (libm::sinf(deg.to_radians()), libm::cosf(deg.to_radians()));
    let turned = |(px, py): (f32, f32)| (x + px * cos - py * sin, y + px * sin + py * cos);
    painter.stroke_circle(x, y, 14.0, 1.5, luma::DIM, 255);
    for (from, to) in [((0.0, 9.0), (0.0, -10.0)), ((0.0, -10.0), (-5.5, -3.5)), ((0.0, -10.0), (5.5, -3.5))] {
        let (from, to) = (turned(from), turned(to));
        painter.stroke_line(from.0, from.1, to.0, to.1, 3.0, true, luma::BRIGHT, 255);
    }
}

/// The dashboard while a route is running: a heading-up map of the streets around the wearer
/// with the route on it, and beside it the next turn, how far it is and when they will arrive.
/// `arrow`: the walking arrow's angle, when it takes the place of the turn's own arrow.
#[inline(never)]
fn draw_drive<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, screen: &Screen, swept: f32, arrow: Option<f32>, connected: bool) {
    let board = board();
    let mut parts = board.nav().split('\u{1f}');
    let mut part = || parts.next().unwrap_or("");
    let (distance, instruction, totals, then, destination, turn) = (part(), part(), part(), part(), part(), part());

    // On foot the title says so. (An older Lens says it only by sending the way to go.)
    let on_foot = parts.next().is_some_and(|bearing| !bearing.is_empty());
    let travel = parts.next().unwrap_or("");
    let title = if on_foot || travel == "w" { "Walking" } else { "Driving" };
    map::small(painter, title, 10.0, 14.0, luma::BRIGHT, TextAlign::Left);
    if let Some(paused) = screen.header.as_bytes().windows(7).rposition(|at| at == b"PAUSED ").map(|at| &screen.header[at..]) {
        let x = 22.0 + painter.measure_text(title, SMALL_SIZE).0;
        map::small(painter, paused, x, 14.0, luma::BRIGHT, TextAlign::Left);
    }
    map::small(painter, &screen.timer, 268.0, 14.0, luma::BRIGHT, TextAlign::Right);
    map::small(painter, destination, 530.0, 14.0, luma::DIM, TextAlign::Right);

    let panel = RectF::from_min_max(8.0, 28.0, 268.0, 156.0);
    let pose = board.pose().unwrap_or(board::Pose { at: (128, 128), cos: 127, sin: 0 });
    map::draw_streets(painter, panel, (138.0, 124.0), pose.at, pose.way(), MAP_SCALE, true);

    match arrow {
        Some(deg) => draw_walking_arrow(painter, 296.0, 52.0, deg),
        None => turns::draw_turn(painter, 298.0, 52.0, 1.25, turn, parts.nth(1).unwrap_or(""), swept),
    }
    painter.draw_text(distance, 320.0, 50.0, 34, luma::BRIGHT, 255, TextAlign::Left);
    // The instruction on at most two lines, broken between words.
    let (mut first, mut second) = (String::<96>::new(), String::<96>::new());
    for word in instruction.split(' ') {
        let mut longer = first.clone();
        if !longer.is_empty() {
            let _ = longer.push(' ');
        }
        let _ = longer.push_str(word);
        if second.is_empty() && painter.measure_text(&longer, 17).0 <= 246.0 {
            first = longer;
        } else {
            if !second.is_empty() {
                let _ = second.push(' ');
            }
            let _ = second.push_str(word);
        }
    }
    painter.with_clip(RectF::from_min_max(280.0, 70.0, 534.0, 160.0), |painter| {
        painter.draw_text(&first, 284.0, 90.0, 17, luma::TEXT, 255, TextAlign::Left);
        painter.draw_text(&second, 284.0, 112.0, 17, luma::TEXT, 255, TextAlign::Left);
        map::small(painter, totals, 284.0, 140.0, luma::DIM, TextAlign::Left);
    });
    if !then.is_empty() {
        let mut next = String::<96>::new();
        let _ = next.push_str("Then: ");
        push_clipped(&mut next, then);
        map::small(painter, &next, 10.0, 174.0, luma::TEXT, TextAlign::Left);
    }
    map::draw_speed(painter, 530.0, 196.0, travel, connected);
    map::small(painter, &screen.footer, 10.0, 204.0, luma::DIM, TextAlign::Left);
}

#[cfg(test)]
mod fit_tests;
#[cfg(test)]
mod kept_list_tests;
#[cfg(test)]
mod late_tests;
#[cfg(test)]
mod talk_tests;
#[cfg(test)]
mod tests;
