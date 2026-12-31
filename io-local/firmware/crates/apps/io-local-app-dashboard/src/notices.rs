//! The history of the phone's notifications: the list, and one of them opened with its buttons.

use super::*;
use crate::reply::Answering;

/// The last option of an opened notification.
const REMOVE: &str = "Remove from the list";

/// The list and what is opened from it, kept by which entry it is: new ones come in at the top
/// and others go while it is being read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The entry the list is on, or the one that is open; 0 while that is still to be seen.
    serial: u16,
    /// How the open one was last seen (`Notice::rev`).
    pub(crate) rev: u8,
    /// Which of its options the crown is on: 0 is "Back", then "Reply" if it can be answered, then its
    /// buttons, then "Remove from the list".
    option: u8,
    /// The crown is on "Clear all", below the list: 1, or 2 once it was pressed and asks for a
    /// second press. `serial` and `rev` are then of the newest entry: one that comes meanwhile
    /// has it ask again.
    clear: u8,
    /// A button of it was pressed: whether the positive one.
    sent: Option<bool>,
    /// Answering it with a ready reply.
    pub(crate) reply: Answering,
}

impl Reading {
    pub(crate) const fn new() -> Self {
        Self { serial: 0, rev: 0, option: 0, clear: 0, sent: None, reply: Answering::No }
    }

    /// `notice` opened by a turn on its banner. That turn has reached "Reply", which only opens a
    /// menu, but no button: a press must not act on what the wearer has not yet seen.
    pub(crate) fn opened(notice: &Notice) -> Self {
        Self { serial: notice.serial, rev: notice.rev, option: notice.can_reply() as u8, ..Self::new() }
    }

    pub(crate) fn mark(&self, hasher: &mut StateHasher) {
        hasher.write_u8(self.option);
        hasher.write_u8(self.clear);
        hasher.write_u8(self.sent.map_or(2, u8::from));
        hasher.write_u8(match self.reply {
            Answering::No => 0,
            Answering::Asked(_) => 1,
            Answering::Out => 2,
            Answering::Choosing(at) => 3 + at,
        });
    }

    /// Nothing left to turn back to on the open one.
    pub(crate) fn at_start(&self) -> bool {
        match self.reply {
            Answering::No => self.option == 0 || self.sent.is_some(),
            Answering::Choosing(at) => at == 0,
            _ => true,
        }
    }

    /// Whether a press now does what cannot be taken back: on the phone, or an entry removed.
    pub(crate) fn acts(&self) -> bool {
        self.option > 0 || self.sent.is_some() || self.reply != Answering::No
    }

    /// Whether a press now empties the list.
    pub(crate) fn clears(&self) -> bool {
        self.clear > 1
    }
}

impl DashboardApp {
    /// Open the list with row `at` chosen.
    pub(crate) fn open_notices(&mut self, at: u8) {
        board_mut().mark_read();
        self.reading = Reading::new();
        self.at = at;
        self.view = View::Notices;
    }

    fn open_notice(&self) -> Option<&'static Notice> {
        board().notices().iter().find(|notice| notice.serial == self.reading.serial)
    }

    /// Keep to the entry that was chosen or opened, whatever came or went since. True when the
    /// open one has gone, and the list is back in front.
    pub(crate) fn sync_notices(&mut self) -> bool {
        if !matches!(self.view, View::Notices | View::Notice) {
            return false;
        }
        let was = self.view;
        let notices = board().notices();
        if self.reading.clear > 0 {
            if let Some(newest) = notices.first() {
                self.at = notices.len() as u8;
                if (newest.serial, newest.rev) != (self.reading.serial, self.reading.rev) {
                    self.reading = Reading { serial: newest.serial, rev: newest.rev, clear: 1, ..Reading::new() };
                }
                return false;
            }
            self.reading = Reading::new();
        }
        if let Some(at) = notices.iter().position(|notice| notice.serial == self.reading.serial) {
            self.at = at as u8;
        } else {
            // Gone, or not looked at yet: the one that is in its place.
            self.at = self.at.min(notices.len().saturating_sub(1) as u8);
            if self.view == View::Notice {
                self.view = View::Notices;
                if self.reading.sent.is_none() && self.reading.reply != Answering::Out {
                    self.say("It is gone from the phone.");
                }
            }
            self.reading = Reading { serial: notices.get(self.at as usize).map_or(0, |notice| notice.serial), ..Reading::new() };
        }
        let Some(notice) = self.open_notice().filter(|_| self.view == View::Notice) else { return was != self.view };
        if notice.rev != self.reading.rev {
            // Its buttons may be others now: back to the one that does nothing.
            (self.reading.rev, self.reading.option, self.reading.sent, self.reading.reply) = (notice.rev, 0, None, Answering::No);
        }
        self.sync_reply();
        if self.reading.sent.is_some() && let Some((uid, taken)) = board_mut().take_acted() && notice.uid() == Some(uid) && !taken {
            self.reading.sent = None;
            self.say("The phone did not take it.");
        }
        false
    }

    /// Up or down the list, and past its last entry to "Clear all".
    pub(crate) fn turn_notices(&mut self, back: bool) {
        let count = board().notices().len();
        self.at = stepped(self.at, back, if count == 0 { 0 } else { count + 1 });
        self.reading = Reading { clear: u8::from(count > 0 && self.at as usize == count), ..Reading::new() };
        self.sync_notices();
    }

    pub(crate) fn turn_notice(&mut self, back: bool) {
        if self.turn_reply(back) {
            return;
        }
        let count = 2 + self.open_notice().map_or(0, |notice| notice.can_reply() as usize + notice.buttons().count());
        self.reading.option = stepped(self.reading.option, back, count);
    }

    pub(crate) fn press_notice(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        if self.view == View::Notices {
            match self.reading.clear {
                0 => {}
                1 => {
                    self.reading.clear = 2;
                    return;
                }
                _ => {
                    self.clear_notices();
                    self.say("Cleared here. The phone keeps its own.");
                    return;
                }
            }
            // With none there is nothing to open: back.
            let Some(notice) = self.open_notice() else {
                self.view = View::Glance;
                return;
            };
            (self.reading.rev, self.reading.option, self.reading.sent, self.reading.reply) = (notice.rev, 0, None, Answering::No);
            self.view = View::Notice;
            return;
        }
        if self.reading.sent.is_some() {
            return;
        }
        let Some(notice) = self.open_notice() else { return };
        if self.press_reply(notice.uid(), sys, cmds) {
            return;
        }
        if self.reading.option == 0 {
            self.view = View::Notices;
            return;
        }
        let reply = notice.can_reply() as usize;
        let option = self.reading.option as usize - 1;
        if reply > 0 && option == 0 {
            return self.open_replies(sys, cmds);
        }
        if option >= reply + notice.buttons().count() {
            // Only here: the phone is told nothing, and keeps it.
            board_mut().remove_notice(notice.serial);
            self.view = View::Notices;
            self.reading = Reading::new();
            self.sync_notices();
            self.say("Removed here. The phone keeps its own.");
            return;
        }
        let button = notice.buttons().nth(option - reply);
        let (Some(uid), Some((_, positive))) = (notice.uid(), button) else { return };
        if !sys.ble_connected {
            self.say("Phone not connected.");
        } else if cmds.push(ShellCmd::PressNotification { uid, positive }).is_ok() {
            self.reading.sent = Some(positive);
        }
    }

    /// The list is emptied by a long press. False if it is not in front or has nothing in it.
    pub(crate) fn clear_notices(&mut self) -> bool {
        let clear = self.view == View::Notices && !board().notices().is_empty();
        if clear {
            board_mut().clear_notices();
            self.reading = Reading::new();
            self.at = 0;
            self.edge.cancel();
        }
        clear
    }

    /// Returns what a press does.
    pub(crate) fn compose_notices(&self, screen: &mut Screen, now: u16, measure: &dyn Fn(&str) -> f32) -> &'static str {
        use core::fmt::Write;
        let notices = board().notices();
        if let (View::Notice, Some(notice)) = (self.view, self.open_notice()) {
            if let Some(hint) = self.compose_reply(notice, screen, measure) {
                return hint;
            }
            who(notice, &mut screen.header);
            push_clipped(&mut screen.header, " - ");
            age(notice, now, &mut screen.header);
            let words = if notice.body.is_empty() { "It has no text." } else { notice.body.as_str() };
            wrap(&mut screen.lines, words, Tone::Bright, BODY_LINES - 1, measure);
            // The buttons are always on the last line.
            while screen.lines.len() < BODY_LINES - 1 {
                let _ = screen.lines.push(Line::default());
            }
            let mut options = String::<96>::new();
            let changed = notice.rev != self.reading.rev;
            let sent = self.reading.sent.filter(|_| !changed);
            let chosen = if changed { 0 } else { self.reading.option as usize };
            let buttons = notice.can_reply() as usize + notice.buttons().count();
            if let Some(sent) = sent {
                push_clipped(&mut options, "Sent to the phone: ");
                push_clipped(&mut options, notice.buttons().find(|(_, positive)| *positive == sent).map_or("", |(name, _)| name));
            } else {
                options_line(notice, chosen, &mut options, measure);
            }
            let mut text = String::<96>::new();
            fit(&mut text, &options, measure);
            let _ = screen.lines.push(Line { text, tone: Tone::Normal });
            return match (sent, chosen, buttons) {
                (Some(_), ..) => "Turn up: notifications",
                (None, 0, 0) => "Press: back - turn: remove it",
                (None, 0, _) => "Press: back - turn: what the phone can do",
                (None, 1, _) if notice.can_reply() => "Press: choose a reply",
                (None, at, all) if at > all => "Press: remove it here, not on the phone",
                _ => "Press: do it on the phone",
            };
        }
        let _ = write!(screen.header, "NOTIFICATIONS - {}", notices.len());
        if notices.is_empty() {
            wrap(&mut screen.lines, "Nothing from your phone yet.", Tone::Dim, 1, measure);
            return "Turn up: menu";
        }
        // One line each, and under the selected one what it said.
        let clear = self.reading.clear;
        let at = if clear > 0 {
            notices.len()
        } else {
            notices.iter().position(|notice| notice.serial == self.reading.serial).unwrap_or(self.at as usize).min(notices.len() - 1)
        };
        let above = if clear > 0 { BODY_LINES - 1 } else { 1 };
        for (row, notice) in notices.iter().enumerate().skip(at.saturating_sub(above)) {
            if screen.lines.is_full() {
                break;
            }
            let mut whole = String::<96>::new();
            push_clipped(&mut whole, if row == at { "> " } else { "  " });
            who(notice, &mut whole);
            push_clipped(&mut whole, " - ");
            age(notice, now, &mut whole);
            let mut text = String::<96>::new();
            fit(&mut text, &whole, measure);
            let tone = if row == at { Tone::Bright } else { Tone::Normal };
            let _ = screen.lines.push(Line { text, tone });
            if row == at {
                let rows = (screen.lines.len() + 2).min(BODY_LINES);
                wrap(&mut screen.lines, &notice.body, Tone::Normal, rows, measure);
            }
        }
        // Last of all, what empties it. It asks once.
        if !screen.lines.is_full() {
            let (words, tone) = match clear {
                0 => ("  Clear all", Tone::Normal),
                1 => ("> Clear all", Tone::Bright),
                _ => ("> Press again to clear", Tone::Bright),
            };
            let _ = screen.lines.push(Line { text: words.try_into().unwrap_or_default(), tone });
        }
        match clear {
            0 => "Press: open - hold: clear all",
            1 => "Press: clear all here, not on the phone",
            _ => "Press: clear - turn up: keep them",
        }
    }
}

/// What the wearer is doing now that alerts can be held for, as far as the phone has told the
/// dashboard (`io_local_protocol::alerts::HOLD_*`): a meeting Lens records or one of the calendar's,
/// and a route. An event of more than three hours is a day marked out, not a meeting.
pub fn doing(sys: &SystemSnapshot) -> u8 {
    use io_local_protocol::alerts::{HOLD_MEETING, HOLD_NAVIGATION};
    let (board, now) = (board(), sys.hour as u16 * 60 + sys.minute as u16);
    let recorded = board.text(FIELD_MODE).unwrap_or("").starts_with("REC");
    let meeting = recorded || home::coming(board, now).any(|event| event.start <= now && event.end - event.start <= 180);
    (if meeting { HOLD_MEETING } else { 0 }) | if board.nav().is_empty() { 0 } else { HOLD_NAVIGATION }
}

/// "Back", "Reply" if it can be answered, its buttons on the phone and "Remove from the list", the chosen one in brackets. Those
/// before that one make room for it when the line does not hold them all.
#[inline(never)]
fn options_line(notice: &Notice, chosen: usize, out: &mut String<96>, measure: &dyn Fn(&str) -> f32) {
    let mut names = ["Back", "", "", "", ""];
    let mut count = 1;
    for name in notice.can_reply().then_some("Reply").into_iter().chain(notice.buttons().map(|(name, _)| name)) {
        names[count] = name;
        count += 1;
    }
    names[count] = REMOVE;
    let mut from = 0;
    loop {
        out.clear();
        for (at, name) in names[..=count].iter().enumerate().skip(from) {
            let ends = if at == chosen { ["[", "]"] } else { ["", ""] };
            for part in [if at > from { "  " } else { "" }, ends[0], name, ends[1]] {
                let _ = out.push_str(part);
            }
        }
        if from >= chosen || measure(out) <= TEXT_WIDTH {
            return;
        }
        from += 1;
    }
}

fn who<const N: usize>(notice: &Notice, out: &mut String<N>) {
    push_clipped(out, &notice.app);
    if !notice.app.is_empty() && !notice.from.is_empty() {
        push_clipped(out, " - ");
    }
    push_clipped(out, &notice.from);
}

fn age<const N: usize>(notice: &Notice, now: u16, out: &mut String<N>) {
    match notice.age_min(now) {
        0 => push_clipped(out, "now"),
        DAY_MIN.. => push_clipped(out, "1 d+"),
        ago => home::span_words(ago, out),
    }
}

#[cfg(test)]
#[path = "notices_tests.rs"]
mod tests;
