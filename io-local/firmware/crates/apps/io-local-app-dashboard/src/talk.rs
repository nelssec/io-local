//! Ask as a conversation: when the page asks the phone to listen without a press.
//!
//! It does once it has been opened from the menu, and once more after each answer that came while
//! the page was open, when that has been up for long enough to read. The phone ends each such
//! turn itself: nobody speaking for eight seconds ends it, and then the page waits for a press.
//! So the microphone is never kept open by a page that is only lying there.

/// The index that goes with a `Listen` for Ask, which says how it came about. Glasses with an
/// older build send 0: their page takes one question and one answer.
pub const SPOKEN: u8 = 1;
/// After an answer, by itself: silence is then not worth a word.
pub const FOLLOW: u8 = 2;
/// The crown was held: what was said before is forgotten first.
pub const AFRESH: u8 = 3;

/// From opening the page to listening. Two presses in the app menu are the way home, and take back
/// what the first opened: the second comes within a third of a second.
pub const OPEN_MS: u32 = 400;

/// How long an answer of so many bytes is left alone to be read, about four words a second.
pub const fn read_ms(bytes: usize) -> u32 {
    let ms = 2_000 + 40 * bytes as u32;
    if ms > 11_000 { 11_000 } else { ms }
}

#[derive(Debug, Clone, Default)]
pub struct Talk {
    /// When to ask the phone to listen, and what as; 0 is never.
    due_ms: u32,
    due: u8,
    /// Something was asked since the page was opened: an answer that comes belongs to it.
    asked: bool,
    /// The answer that is up has been followed already.
    followed: bool,
    /// What is being listened for now was begun after an answer, by the page.
    alone: bool,
    /// An answer has come: there is a conversation to go on with, or to end.
    going: bool,
}

impl Talk {
    pub const fn new() -> Self {
        Self { due_ms: 0, due: 0, asked: false, followed: false, alone: false, going: false }
    }

    pub fn opened(&mut self, now_ms: u32) {
        *self = Self::new();
        self.set(now_ms.wrapping_add(OPEN_MS), SPOKEN);
    }

    pub fn pressed(&mut self) {
        self.due = 0;
        self.asked = true;
        self.alone = false;
        // Pressed while the answer was being read: this is its follow-up.
        self.followed = true;
    }

    /// Begin again. `false` when there is nothing to forget.
    pub fn held(&mut self, now_ms: u32) -> bool {
        if self.going {
            self.going = false;
            self.alone = false;
            self.followed = true;
            self.set(now_ms, AFRESH);
            return true;
        }
        false
    }

    fn set(&mut self, at_ms: u32, how: u8) {
        self.due_ms = at_ms;
        self.due = how;
    }

    /// `shown` is, while the page is in front, whether its answer has just come and how long it
    /// is; `free` whether nothing is being listened to or worked out. Returns the index of a
    /// `Listen` to send now.
    pub fn tick(&mut self, now_ms: u32, shown: Option<(bool, usize)>, free: bool) -> Option<u8> {
        let Some((come, bytes)) = shown else {
            *self = Self::new();
            return None;
        };
        if !come {
            self.followed = false;
            if self.due == FOLLOW {
                self.due = 0;
            }
        } else if self.asked && !self.followed {
            self.followed = true;
            self.going = true;
            self.set(now_ms.wrapping_add(read_ms(bytes)), FOLLOW);
        }
        if self.due == 0 || (now_ms.wrapping_sub(self.due_ms) as i32) < 0 {
            return None;
        }
        let how = core::mem::take(&mut self.due);
        if !free {
            return None;
        }
        self.asked = true;
        self.alone = how == FOLLOW;
        Some(how)
    }

    /// Nothing else wakes the page when its time has come.
    pub fn due_in(&self, now_ms: u32) -> Option<u32> {
        (self.due != 0).then(|| (self.due_ms.wrapping_sub(now_ms) as i32).max(20) as u32)
    }

    /// The display stays on: about to listen.
    pub fn reading(&self) -> bool {
        self.due != 0
    }

    pub fn alone(&self) -> bool {
        self.alone
    }

    pub fn going(&self) -> bool {
        self.going
    }

    pub fn mark(&self) -> u8 {
        self.alone as u8 | (self.going as u8) << 1
    }
}
