//! Answering a message with one of a few ready replies.
//!
//! The iPhone's notification service takes no text, so a reply goes by Lens: the glasses ask it for
//! the ready replies when the menu opens, and tell it which was chosen and who the message is from.
//! What became of it comes back as words, shown as a banner because the message has often gone from
//! the phone, and its page with it, by then. The glasses never say by themselves that one was sent.
//!
//! The replies are Lens's to keep: here they last as long as the menu, and nothing is put in the log.

use super::*;
use io_local_bt::ancs::PhoneNotification;

/// The apps whose notifications can be answered: the ones Lens knows a way for (`ReadyReply.swift`).
const ANSWERED: [&str; 3] = ["com.apple.MobileSMS", "net.whatsapp.WhatsApp", "ph.telegra.Telegraph"];

pub(crate) fn answers_app(app: &str) -> bool {
    ANSWERED.iter().any(|known| known.eq_ignore_ascii_case(app))
}

/// How long Lens is given for the ready replies, the phone for whom a message is from, and Lens for
/// what became of the reply. Lens gives up sooner than this itself, and says so.
const MENU_MS: u32 = 6_000;
const SENDER_MS: u32 = 8_000;
const OUTCOME_MS: u32 = 60_000;

/// Where the reply on the open notification has got to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Answering {
    #[default]
    No,
    /// The ready replies were asked for, at this time.
    Asked(u32),
    /// The crown is on one of them, or with 0 on "Back".
    Choosing(u8),
    /// One was chosen, and nothing is known of it yet.
    Out,
}

/// How far a reply has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    None,
    /// Chosen: the phone is asked whom the message is from.
    Sender,
    /// Lens has it.
    Lens,
}

const REPLIES_BYTES: usize = 126;

/// The menu last opened, and the reply chosen from it. (All zero at the start, as the board must be.)
pub(crate) struct Replies {
    /// The replies on the menu, parts separated by [`SEPARATOR`]; and once one is chosen, in the same
    /// place, whose message it answers: the app and the title.
    text: String<REPLIES_BYTES>,
    group: bool,
    /// The number of the menu. An answer that names another is to one that was closed.
    tag: u8,
    /// Nothing was heard yet of what became of the reply.
    open: bool,
    way: Way,
    index: u8,
    uid: u32,
    since_ms: u32,
}

impl Replies {
    pub(crate) const fn new() -> Self {
        Self { text: String::new(), group: false, tag: 0, open: false, way: Way::None, index: 0, uid: 0, since_ms: 0 }
    }

    fn labels(&self) -> impl Iterator<Item = &str> {
        self.text.split(SEPARATOR as char).filter(|part| !part.is_empty()).take(MAX_REPLIES)
    }

    /// [`FIELD_REPLIES`]. False if it is not for the menu that is open.
    pub(crate) fn take(&mut self, text: &str) -> bool {
        let Some((tag, labels)) = text.split_once(SEPARATOR as char) else { return false };
        if self.way != Way::None || tag.parse() != Ok(self.tag) {
            return false;
        }
        self.text.clear();
        push_clipped(&mut self.text, labels);
        true
    }

    #[inline(never)]
    fn banner(&mut self, words: &str) -> CardBanner {
        self.way = Way::None;
        let mut all = String::new();
        push_clipped(&mut all, words);
        CardBanner { title: "Reply", ms: banner_ms(all.len()), words: all }
    }

    /// [`FIELD_REPLIED`]: the banner for it, once.
    pub(crate) fn outcome(&mut self, text: &str) -> Option<CardBanner> {
        let (tag, words) = text.split_once(SEPARATOR as char)?;
        if tag.parse() != Ok(self.tag) || !core::mem::take(&mut self.open) {
            return None;
        }
        Some(self.banner(words))
    }
}

/// The phone said whom a message is from. True if a reply is to go to them now ([`reply_frame`]):
/// only for the message that was answered, once, and not after the wearer was told that it was not sent.
pub fn reply_from(one: &PhoneNotification) -> bool {
    let replies = board_mut().replies_mut();
    if replies.way != Way::Sender || replies.uid != one.uid {
        return false;
    }
    (replies.way, replies.since_ms, replies.group) = (Way::Lens, uptime_ms(), !one.message.is_empty());
    replies.text.clear();
    for part in [one.app.as_str(), "\u{1f}", one.title.as_str()] {
        let _ = replies.text.push_str(part);
    }
    true
}

/// Whether the phone is still to be asked whom the message is from.
pub fn reply_asks() -> bool {
    board().replies().way == Way::Sender
}

/// The payload that has Lens send the reply; 0 bytes if there is none to send.
pub fn reply_frame(out: &mut [u8]) -> usize {
    let replies = board().replies();
    if replies.way != Way::Lens {
        return 0;
    }
    io_local_bt::dashboard_wire::encode_reply(replies.index, replies.tag, replies.group, &replies.text, out).unwrap_or(0)
}

/// The reply could not be handed on, neither to the phone nor to Lens: the banner that says so.
pub fn reply_failed() -> Option<CardBanner> {
    let replies = board_mut().replies_mut();
    if replies.way == Way::None {
        return None;
    }
    replies.open = false;
    Some(replies.banner("Not sent. The iPhone did not answer."))
}

/// A reply nothing more was heard of. To be asked whenever `late_tick` is, whatever the display shows.
pub fn reply_overdue() -> Option<CardBanner> {
    let replies = board_mut().replies_mut();
    let waited = uptime_ms().wrapping_sub(replies.since_ms);
    match replies.way {
        Way::Sender if waited >= SENDER_MS => reply_failed(),
        // It may have been sent and only the word of it lost, so neither is claimed.
        Way::Lens if waited >= OUTCOME_MS => Some(replies.banner("No answer from Lens. Look on the iPhone if it was sent.")),
        _ => None,
    }
}

impl Notice {
    /// Whether a reply can go to whoever it is from.
    pub(crate) fn can_reply(&self) -> bool {
        self.answered && self.uid().is_some()
    }
}

impl DashboardApp {
    /// Follow what the phone said since: its replies, or that it sends none.
    pub(crate) fn sync_reply(&mut self) {
        let replies = board().replies();
        self.reading.reply = match self.reading.reply {
            Answering::Asked(_) if !replies.open => Answering::No,
            Answering::Asked(_) if !replies.text.is_empty() => Answering::Choosing(0),
            Answering::Asked(since) if self.now_ms.wrapping_sub(since) >= MENU_MS && self.now_ms >= since => {
                board_mut().replies_mut().open = false;
                self.say("No answer from Lens.");
                Answering::No
            }
            Answering::Out if replies.way == Way::None => Answering::No,
            now => now,
        };
    }

    /// The crown on the reply menu. False if it is not open.
    pub(crate) fn turn_reply(&mut self, back: bool) -> bool {
        if let Answering::Choosing(at) = &mut self.reading.reply {
            *at = stepped(*at, back, 1 + board().replies().labels().count());
        }
        self.reading.reply != Answering::No
    }

    /// "Reply" was pressed: ask for the ready replies.
    pub(crate) fn open_replies(&mut self, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) {
        if board().replies().way != Way::None {
            return self.say("The last reply is still on its way.");
        }
        let tag = board().replies().tag.wrapping_add(1);
        if self.act(sys, cmds, DashboardActionKind::ReplyOpen, 0, Some(0), tag) {
            let replies = board_mut().replies_mut();
            (replies.tag, replies.open) = (tag, true);
            replies.text.clear();
            self.reading.reply = Answering::Asked(sys.now_ms);
        }
    }

    /// A press while the reply menu is open. False if it is not.
    pub(crate) fn press_reply(&mut self, uid: Option<u32>, sys: &SystemSnapshot, cmds: &mut ShellCmdQueue) -> bool {
        match self.reading.reply {
            Answering::No => return false,
            Answering::Asked(_) | Answering::Out => {}
            Answering::Choosing(0) => self.reading.reply = Answering::No,
            Answering::Choosing(at) => {
                let replies = board_mut().replies_mut();
                let (index, tag) = (at - 1, replies.tag);
                if !sys.ble_connected {
                    self.say("Phone not connected.");
                } else if let Some(uid) = uid
                    && cmds.push(ShellCmd::Reply { uid, index, tag }).is_ok()
                {
                    (replies.way, replies.uid, replies.index, replies.since_ms) = (Way::Sender, uid, index, uptime_ms());
                    self.reading.reply = Answering::Out;
                }
            }
        }
        true
    }

    /// The reply menu, in place of the notification. (Kept out of `compose`, which it would swell.) Returns what a press does, if it is open.
    #[inline(never)]
    pub(crate) fn compose_reply(&self, notice: &Notice, screen: &mut Screen, measure: &dyn Fn(&str) -> f32) -> Option<&'static str> {
        if self.reading.reply == Answering::No || notice.rev != self.reading.rev {
            return None;
        }
        push_clipped(&mut screen.header, "REPLY - ");
        push_clipped(&mut screen.header, &notice.from);
        wrap(&mut screen.lines, &notice.body, Tone::Dim, 1, measure);
        let Answering::Choosing(at) = self.reading.reply else {
            let asked = matches!(self.reading.reply, Answering::Asked(_));
            wrap(&mut screen.lines, if asked { "Asking Lens for your replies..." } else { "Passing it to your iPhone..." }, Tone::Normal, BODY_LINES, measure);
            return Some("");
        };
        for (row, name) in core::iter::once("Back").chain(board().replies().labels()).enumerate() {
            // At most `REPLY_BYTES` letters, which is a line of ordinary writing.
            let mut line = Line { text: String::new(), tone: if row == at as usize { Tone::Bright } else { Tone::Normal } };
            push_clipped(&mut line.text, if row == at as usize { "> " } else { "  " });
            push_clipped(&mut line.text, name);
            let _ = screen.lines.push(line);
        }
        Some(if at == 0 { "Press: back - turn: replies" } else { "Press: send this" })
    }

    /// Open the notification whose banner has this number, on what can be done with it.
    pub(crate) fn open_banner(&mut self, banner: u32) {
        use io_local_protocol::alerts::{AlertKind, banner_id, same_banner};
        let of = |notice: &&Notice| notice.uid().is_some_and(|uid| same_banner(banner_id(uid, AlertKind::Other), banner));
        match board().notices().iter().find(of) {
            Some(notice) => {
                self.reading = notices::Reading::opened(notice);
                self.view = View::Notice;
            }
            None => self.open_notices(0),
        }
    }
}

#[cfg(test)]
#[path = "reply_tests.rs"]
mod tests;
