//! The to-dos with the phone in another room: what can be added here, what waits to be told, and
//! the whole list over a restart.
//!
//! The list is one record in the store the dashboards and scripts are in (`io_local_storage::dash_log`,
//! its last place). It is written a few seconds after the wearer did something, a minute after
//! the phone sent another list, and otherwise only so that its age stays about right: never for a list
//! that is the same.

use heapless::{String, Vec};
use io_local_layout::link::{Keep, NotKept};

use super::*;
use crate::fresh::About;

/// The seconds from 1970 to the start of 2020, from which the glasses count for the phone.
pub const YEAR_2020: u32 = 1_577_836_800;
/// What the last thing that can be added is called. The phone makes a to-do of the moment.
pub const LATER: &str = "Remind me later";
/// How many added here wait for the phone.
pub const MAX_ADDS: usize = 8;

/// After what the wearer did; after what the phone sent; and when the store would not take it.
const SOON_MS: u32 = 5_000;
const LATER_MS: u32 = 60_000;
const REFUSED_MS: u32 = 600_000;
/// A list that is the same is written again once the time it is from is this much behind.
const SAME_S: u32 = 2 * 3_600;
/// Of a list from an unknown time: old at once. And no age is counted further than this.
const UNKNOWN_AGE_S: u32 = 3_600;
const MOST_AGE_S: u32 = 30 * 86_400;

const VERSION: u8 = 1;
const NAME: &str = "To-dos";
/// The most a list takes: version and time; the to-dos with their tag, title and due; the quick items;
/// the ticks; and what was added.
const SAVED_BYTES: usize = 5 + 1 + MAX_TODOS * (3 + 2 + 80 + 24) + 1 + QUICK_BYTES + 1 + 3 * MAX_TODOS + 1 + 7 * MAX_ADDS;
const _: () = assert!(SAVED_BYTES <= io_local_layout::MAX_BYTES);

/// A to-do added on the glasses that the phone does not have yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Add {
    /// [`quick_tag`] of its title, or 0 for [`LATER`].
    pub tag: u32,
    /// When, in seconds from the start of 2020 on the glasses' clock. No two have the same.
    pub at: u32,
}

/// What the firmware is to do about the list on the storage chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keeping {
    Nothing,
    Load,
    Save,
}

/// All zeros when new, like the rest of the board.
pub(super) struct OwnList {
    /// As the phone sent it (`FIELD_TODO_QUICK`): empty when nothing can be added here.
    quick: String<QUICK_BYTES>,
    waiting: Vec<Add, MAX_ADDS>,
    /// The phone can be told of the first that waits.
    pub(super) tell: bool,
    /// The list saved before the start has been looked for: it may be written over.
    loaded: bool,
    /// Something may have changed since it was written; when to look.
    due: bool,
    due_ms: u32,
    /// Of what is stored: when it was known to be so, and a checksum of the rest.
    stored_at: u32,
    stored: u32,
}

impl OwnList {
    pub(super) const fn new() -> Self {
        Self { quick: String::new(), waiting: Vec::new(), tell: false, loaded: false, due: false, due_ms: 0, stored_at: 0, stored: 0 }
    }
}

struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        if let Some(place) = self.out.get_mut(self.len..self.len + bytes.len()) {
            place.copy_from_slice(bytes);
            self.len += bytes.len();
        }
    }

    fn tag(&mut self, tag: u32) {
        self.put(&tag.to_be_bytes()[1..]);
    }

    fn text(&mut self, text: &str) {
        self.put(&[text.len() as u8]);
        self.put(text.as_bytes());
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|bytes| bytes[0])
    }

    fn tag(&mut self) -> Option<u32> {
        self.take(3).map(|b| u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    fn word(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn text(&mut self) -> Option<&'a str> {
        let len = self.byte()? as usize;
        core::str::from_utf8(self.take(len)?).ok()
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5, |hash, &byte| (hash ^ byte as u32).wrapping_mul(0x0100_0193))
}

impl Board {
    /// What can be added here, but for [`LATER`].
    pub fn quick(&self) -> impl Iterator<Item = &str> {
        parts(&self.own.quick).skip(1).filter(|title| !title.is_empty()).take(MAX_QUICK)
    }

    /// The phone (this one, or before it went away) takes what is added here.
    pub fn can_add(&self) -> bool {
        !self.own.quick.is_empty()
    }

    /// Added here and not yet a to-do on the phone, oldest first.
    pub fn waiting(&self) -> &[Add] {
        &self.own.waiting
    }

    /// Rows of the to-dos' page: the phone's, those that wait, and "Add".
    pub fn todo_rows(&self) -> usize {
        self.todos().len() + self.own.waiting.len() + usize::from(self.can_add())
    }

    pub(super) fn take_quick(&mut self, text: &str) {
        // Another first part is from a Lens to come, which says something else with it.
        set_parts(&mut self.own.quick, if parts(text).next() == Some("1") { text } else { "" });
        self.own.tell = true;
        self.keep_later();
    }

    /// Adds a quick item, or with `None` [`LATER`], at `now` (0: the time is not known). Its place among
    /// those that wait, or `None` when there is no room. `linked`: the phone can be told at once.
    pub fn add(&mut self, title: Option<&str>, now: u32, linked: bool) -> Option<usize> {
        let mut at = now;
        while self.own.waiting.iter().any(|add| add.at == at) {
            at += 1;
        }
        self.own.waiting.push(Add { tag: title.map_or(0, quick_tag), at }).ok()?;
        self.own.tell |= linked;
        self.own_changed();
        Some(self.own.waiting.len() - 1)
    }

    pub fn take_back(&mut self, row: usize) {
        if row < self.own.waiting.len() {
            self.own.waiting.remove(row);
            self.own_changed();
        }
    }

    /// The phone has made a to-do of the one by this name: it is let go, and the next is told of.
    pub(super) fn added(&mut self, at: u32) {
        self.own.waiting.retain(|add| add.at != at);
        self.own.tell = true;
        self.keep_soon();
    }

    /// The first that waits, once after each moment at which the phone can be told: its list has come,
    /// it has taken the one before, or one was added while it is there.
    pub fn late_add(&mut self) -> Option<Add> {
        if core::mem::take(&mut self.own.tell) { self.own.waiting.first().copied() } else { None }
    }

    fn own_changed(&mut self) {
        self.keep_soon();
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn keep_soon(&mut self) {
        self.keep_in(SOON_MS);
    }

    pub(super) fn keep_later(&mut self) {
        self.keep_in(LATER_MS);
    }

    /// Looked at in `ms`, or before that if it was to be already.
    fn keep_in(&mut self, ms: u32) {
        let at = uptime_ms().wrapping_add(ms);
        if !self.own.loaded {
            // What is stored is read first, and that is not put off by this.
            self.own.due = true;
        } else if !self.own.due || (at.wrapping_sub(self.own.due_ms) as i32) < 0 {
            (self.own.due, self.own.due_ms) = (true, at);
        }
    }

    pub fn list_waits(&mut self, ms: u32) {
        self.own.due_ms = uptime_ms().wrapping_add(ms);
    }

    pub fn list_keeping(&self, now_ms: u32) -> Keeping {
        let now = (now_ms.wrapping_sub(self.own.due_ms) as i32) >= 0;
        if !self.own.loaded && now {
            Keeping::Load
        } else if self.own.loaded && self.own.due && now {
            Keeping::Save
        } else {
            Keeping::Nothing
        }
    }

    /// The list as it is stored, in `out`: how many bytes. The first five are the version and the time.
    fn save_list(&self, at: u32, out: &mut [u8]) -> usize {
        let mut to = Writer { out, len: 0 };
        to.put(&[VERSION]);
        to.put(&at.to_le_bytes());
        to.put(&[self.todos().len() as u8]);
        for todo in self.todos() {
            to.tag(todo.tag);
            to.text(&todo.title);
            // By how much it is late is another word each hour, and wrong by the time it is read.
            to.text(if todo.due.starts_with("overdue") { "overdue" } else { &todo.due });
        }
        to.text(&self.own.quick);
        to.put(&[self.ticks.len() as u8]);
        self.ticks.iter().for_each(|tick| to.tag(tick.tag));
        to.put(&[self.own.waiting.len() as u8]);
        for add in &self.own.waiting {
            to.tag(add.tag);
            to.put(&add.at.to_le_bytes());
        }
        to.len
    }

    pub fn keep_list(&mut self, shelf: &mut impl Keep, place: u8, clock: u32) {
        let old_s = self.ages.at_ms(About::Todos).map(|at| uptime_ms().wrapping_sub(at) / 1_000);
        let at = old_s.filter(|_| clock != 0).map_or(0, |old| clock.saturating_sub(old));
        let mut out = [0u8; SAVED_BYTES];
        let len = self.save_list(at, &mut out);
        let sum = checksum(&out[5..len]);
        // A time that is not known now is no reason to write.
        if sum == self.own.stored && (at == 0 || at.abs_diff(self.own.stored_at) < SAME_S) {
            self.own.due = false;
            return;
        }
        match shelf.put(place, Some((NAME, &out[..len]))) {
            Ok(true) => (self.own.due, self.own.stored, self.own.stored_at) = (false, sum, at),
            Ok(false) => self.list_waits(0),
            Err(NotKept::Later) => self.list_waits(1_000),
            Err(_) => self.list_waits(REFUSED_MS),
        }
    }

    pub fn load_list(&mut self, shelf: &mut impl Keep, place: u8, clock: u32) {
        self.own.loaded = true;
        self.own.due_ms = uptime_ms().wrapping_add(SOON_MS);
        let mut saved = [0u8; io_local_layout::MAX_BYTES];
        if let Some(len) = shelf.read(place, &mut saved)
            && saved[0] == VERSION
        {
            self.own.stored = checksum(&saved[5.min(len)..len]);
            let _ = self.read_list(&saved[1..len], clock);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Takes a stored list as far as it can be read. What has come since the start stands.
    fn read_list(&mut self, saved: &[u8], clock: u32) -> Option<()> {
        let mut from = Reader(saved);
        let at = from.word()?;
        self.own.stored_at = at;
        let known = at != 0 && clock >= at;
        // The phone has sent its list already: then only what waits to be told is of use.
        let newer = self.ages.at_ms(About::Todos).is_some();
        let count = from.byte()? as usize;
        for row in 0..count {
            let (tag, title, due) = (from.tag()?, from.text()?, from.text()?);
            if newer || row >= MAX_TODOS {
                continue;
            }
            // "3:00 PM" and "tmrw" are said of the day they were sent.
            let same_day = known && at / 86_400 == clock / 86_400;
            let todo = &mut self.todos[row];
            set(&mut todo.title, title);
            set(&mut todo.due, if same_day || due == "overdue" { due } else { "" });
            todo.tag = tag;
            // Not to be acted on with the phone until it has sent its own.
            self.todo_list = ListState { count: row as u8 + 1, rev: 0, partial: true };
        }
        if !newer {
            let age_s = if known { (clock - at).min(MOST_AGE_S) } else { UNKNOWN_AGE_S };
            self.ages.set(About::Todos, uptime_ms().wrapping_sub(age_s * 1_000));
        }
        let quick = from.text()?;
        if self.own.quick.is_empty() {
            set_parts(&mut self.own.quick, quick);
        }
        for _ in 0..from.byte()? {
            let tag = from.tag()?;
            if !self.ticks.iter().any(|tick| tick.tag == tag) {
                let _ = self.ticks.push(Tick { tag, told: false });
            }
        }
        let new = core::mem::take(&mut self.own.waiting);
        for _ in 0..from.byte()? {
            let _ = self.own.waiting.push(Add { tag: from.tag()?, at: from.word()? });
        }
        for add in new {
            if !self.own.waiting.iter().any(|old| old.at == add.at) {
                let _ = self.own.waiting.push(add);
            }
        }
        // The list may have come before these were known.
        self.tell |= newer && !self.ticks.is_empty();
        self.own.tell |= newer;
        Some(())
    }
}
