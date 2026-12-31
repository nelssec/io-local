//! The phone's notifications, kept for reading back: newest first, one entry for each.
//!
//! A phone numbers its notifications anew at every connection. While an entry has the phone's
//! number it follows the phone: changed there it changes here, removed there it is gone here, and
//! its buttons can be pressed. After a lost connection it is found again by what it says.
//!
//! Nothing in here leaves the glasses, and nothing of it is ever put in the log.

use super::{Board, DAY_MIN, set, uptime_ms};
use heapless::{String, Vec};

/// Phone notifications kept for looking back at.
pub const MAX_NOTICES: usize = 20;
/// The same words again this soon are the same notification once more: no second banner.
const AGAIN_MS: u32 = 60_000;

/// One phone notification, as kept for the history screen.
#[derive(Debug, Clone, Default)]
pub struct Notice {
    /// The app's name, or "" for an app only let through by "all other apps".
    pub app: String<16>,
    pub from: String<40>,
    pub body: String<240>,
    /// What the phone's two buttons for it say, or "".
    positive: String<16>,
    negative: String<16>,
    /// When it arrived, in minutes after midnight.
    pub minute: u16,
    /// When it arrived by the glasses' own clock (see [`super::uptime`]): `minute` has no day.
    at_ms: u32,
    /// It came a day ago or longer. Noted while that can still be told: the glasses' own clock
    /// comes round after 49 days.
    old: bool,
    /// The phone's number for it, while `linked`.
    uid: u32,
    linked: bool,
    /// It is from an app whose messages can be answered (see `crate::reply`).
    pub(crate) answered: bool,
    /// Which entry this is, whatever its place in the list. Never 0.
    pub(crate) serial: u16,
    /// Goes up when it changes.
    pub(crate) rev: u8,
}

impl Notice {
    /// How long ago it came, in minutes, when it is `now` by the clock: [`DAY_MIN`] for a day
    /// and anything longer. The clock gives the minutes, the time the glasses ran the day.
    pub fn age_min(&self, now: u16) -> u16 {
        // It came before the time was known: only how long the glasses ran since.
        if self.minute == crate::NO_TIME && !self.old {
            return (uptime_ms().wrapping_sub(self.at_ms) / 60_000).min(DAY_MIN as u32) as u16;
        }
        let by_clock = (now % DAY_MIN + DAY_MIN - self.minute % DAY_MIN) % DAY_MIN;
        let ran = uptime_ms().wrapping_sub(self.at_ms) / 60_000;
        // Nearer to a day more than the clock shows than to what it shows.
        if self.old || ran >= by_clock as u32 + DAY_MIN as u32 / 2 { DAY_MIN } else { by_clock }
    }

    /// The phone's number for it, while the phone can be told about it.
    pub fn uid(&self) -> Option<u32> {
        self.linked.then_some(self.uid)
    }

    /// The names of its buttons on the phone that can be pressed from here, the negative one
    /// first, and whether each is the positive one.
    pub fn buttons(&self) -> impl Iterator<Item = (&str, bool)> {
        [(self.negative.as_str(), false), (self.positive.as_str(), true)].into_iter().filter(|(name, _)| self.linked && !name.is_empty())
    }

    fn says(&self, seen: &Seen<'_>) -> bool {
        fn same<const N: usize>(kept: &String<N>, now: &str) -> bool {
            let mut cut = String::<N>::new();
            set(&mut cut, now);
            cut == *kept
        }
        same(&self.app, seen.app) && same(&self.from, seen.from) && same(&self.body, seen.body)
    }
}

/// A notification as the phone tells of it. Without a number it is one no phone can be asked about.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen<'a> {
    pub uid: Option<u32>,
    pub app: &'a str,
    pub from: &'a str,
    pub body: &'a str,
    pub positive: &'a str,
    pub negative: &'a str,
}

pub(crate) struct History {
    notices: Vec<Notice, MAX_NOTICES>,
    /// How many of the first ones came in since the history was last opened.
    unread: u8,
    /// The number last given to an entry.
    serial: u16,
    /// What the phone said to the last button pressed: which notification, and 1 if it would not,
    /// 2 if it did. Not an `Option`: nothing of the board may be other than zero at the start (see
    /// `Board::has_agents`).
    acted: (u32, u8),
}

impl History {
    pub(crate) const fn new() -> Self {
        Self { notices: Vec::new(), unread: 0, serial: 0, acted: (0, 0) }
    }
}

impl Board {
    /// Keep a notification of which nothing more will be heard. The oldest makes room for it.
    pub fn notified(&mut self, app: &str, from: &str, body: &str, minute: u16) {
        self.notice_new(&Seen { app, from, body, ..Seen::default() }, minute);
    }

    /// Keep a notification that has just come. Whether to show a banner for it: not for one
    /// that said the same a moment ago.
    pub fn notice_new(&mut self, seen: &Seen<'_>, minute: u16) -> bool {
        self.age_notices();
        let now = uptime_ms();
        let list = &self.history.notices;
        // The same number is the same one. So are the same words, unless the phone still has the
        // one that said them before: then somebody has said "ok" twice.
        let again = list.iter().position(|kept| {
            seen.uid.is_some() && kept.uid() == seen.uid || kept.says(seen) && seen.uid.is_some() && (!kept.linked || now.wrapping_sub(kept.at_ms) < AGAIN_MS)
        });
        let banner = again.is_none_or(|at| !list[at].says(seen) || now.wrapping_sub(list[at].at_ms) >= AGAIN_MS);
        self.keep_notice(again, seen, minute);
        banner
    }

    /// A notification that is kept says something else. It is moved to the front as a new one;
    /// if only its buttons changed it stays as it is.
    pub fn notice_changed(&mut self, seen: &Seen<'_>, minute: u16) {
        let at = self.history.notices.iter().position(|kept| kept.uid().is_some() && kept.uid() == seen.uid);
        match at {
            Some(at) if self.history.notices[at].says(seen) => self.link_notice(at, seen),
            _ => {
                self.age_notices();
                self.keep_notice(at, seen, minute);
            }
        }
    }

    /// The phone had this one before it connected: an entry that says the same follows it again.
    pub fn notice_old(&mut self, seen: &Seen<'_>) {
        if let Some(at) = self.history.notices.iter().position(|kept| !kept.linked && kept.says(seen)) {
            self.link_notice(at, seen);
        }
    }

    fn link_notice(&mut self, at: usize, seen: &Seen<'_>) {
        let kept = &mut self.history.notices[at];
        (kept.linked, kept.uid) = (seen.uid.is_some(), seen.uid.unwrap_or(0));
        set(&mut kept.positive, seen.positive);
        set(&mut kept.negative, seen.negative);
        kept.rev = kept.rev.wrapping_add(1);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Put `seen` first, in place of the entry at `was` if it is one that is kept already.
    fn keep_notice(&mut self, was: Option<usize>, seen: &Seen<'_>, minute: u16) {
        let history = &mut self.history;
        let mut kept = match was {
            Some(at) => {
                if at < history.unread as usize {
                    history.unread -= 1;
                }
                history.notices.remove(at)
            }
            None => {
                if history.notices.is_full() {
                    history.notices.pop();
                    history.unread = history.unread.min(MAX_NOTICES as u8 - 1);
                }
                history.serial = history.serial.wrapping_add(1).max(1);
                Notice { serial: history.serial, ..Notice::default() }
            }
        };
        (kept.minute, kept.at_ms, kept.old) = (minute, uptime_ms(), false);
        set(&mut kept.app, seen.app);
        set(&mut kept.from, seen.from);
        set(&mut kept.body, seen.body);
        let _ = history.notices.insert(0, kept);
        history.unread += 1;
        self.link_notice(0, seen);
    }

    /// The phone has it no longer.
    pub fn notice_gone(&mut self, uid: u32) {
        self.drop_notice(|kept| kept.uid() == Some(uid));
    }

    /// The wearer is done with the entry of this [`Notice::serial`]. The phone keeps its own, and
    /// what it says of it from now on is not followed.
    pub(crate) fn remove_notice(&mut self, serial: u16) {
        self.drop_notice(|kept| kept.serial == serial);
    }

    fn drop_notice(&mut self, which: impl Fn(&Notice) -> bool) {
        if let Some(at) = self.history.notices.iter().position(which) {
            self.history.notices.remove(at);
            if at < self.history.unread as usize {
                self.history.unread -= 1;
            }
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Empty the history. The phone keeps its own.
    pub fn clear_notices(&mut self) {
        self.history.notices.clear();
        self.history.unread = 0;
        self.revision = self.revision.wrapping_add(1);
    }

    /// The connection is lost: the phone's numbers mean nothing at the next.
    pub fn unlink_notices(&mut self) {
        for kept in &mut self.history.notices {
            // Its buttons go with the number.
            kept.rev = kept.rev.wrapping_add(kept.linked as u8);
            kept.linked = false;
        }
        self.history.acted = (0, 0);
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn notice_of(&mut self, uid: u32) -> Option<&mut Notice> {
        self.history.notices.iter_mut().find(|kept| kept.uid() == Some(uid))
    }

    /// Whether the entry with this number is kept, and whether any has none.
    pub fn has_notice(&self, uid: u32) -> bool {
        self.history.notices.iter().any(|kept| kept.uid() == Some(uid))
    }

    pub fn has_lost_notices(&self) -> bool {
        self.history.notices.iter().any(|kept| !kept.linked)
    }

    /// The phone's answer to a button pressed here.
    pub fn notice_acted(&mut self, uid: u32, taken: bool) {
        self.history.acted = (uid, 1 + taken as u8);
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn take_acted(&mut self) -> Option<(u32, bool)> {
        let (uid, said) = core::mem::take(&mut self.history.acted);
        (said != 0).then_some((uid, said == 2))
    }

    /// Note which notifications are a day old: looked at now and then, for `Notice::age_min`.
    pub(crate) fn age_notices(&mut self) {
        let now = uptime_ms();
        for notice in &mut self.history.notices {
            notice.old |= now.wrapping_sub(notice.at_ms) >= DAY_MIN as u32 * 60_000;
        }
    }

    /// Phone notifications, newest first.
    pub fn notices(&self) -> &[Notice] {
        &self.history.notices
    }

    /// How many notifications came in since the history screen was last opened.
    pub fn unread(&self) -> usize {
        (self.history.unread as usize).min(self.history.notices.len())
    }

    pub fn mark_read(&mut self) {
        if self.history.unread != 0 {
            self.history.unread = 0;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Notices opened by a press that is being taken back are as new as they were.
    pub(crate) fn unread_again(&mut self, count: u8) {
        if count > self.history.unread {
            self.history.unread = count.min(MAX_NOTICES as u8);
            self.revision = self.revision.wrapping_add(1);
        }
    }
}
