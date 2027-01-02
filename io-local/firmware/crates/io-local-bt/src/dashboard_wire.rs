//! Wire names and numbers for the dashboard channel (`Business::AppUpdate`, kinds 5 and 7).
//!
//! Kind 5 (phone to glasses) carries one ready-made UTF-8 value: `{"field":"<name>"}` for a plain
//! field, or `{"field":"<name>","index":I,"count":N,"rev":R}` for one row of a list. A list is
//! pushed row by row, first row first; it is complete when row `N-1` arrives, and `count` 0 empties
//! it. Parts of a row are separated by [`SEPARATOR`].
//!
//! Kind 7 (glasses to phone) is one thing the wearer did: `{"action":"<name>","index":I,"rev":R,
//! "arg":A}`. `rev` is the revision of the list the wearer was looking at, so the phone can refuse
//! an action aimed at a list it has since replaced.

use core::fmt::Write;

use heapless::String;

use crate::rnlink::{self, RnLinkError};

pub const KIND_FIELD: u32 = 5;
pub const KIND_ACTION: u32 = 7;

/// Separates the parts of a list row (ASCII unit separator).
pub const SEPARATOR: u8 = 0x1F;

pub const FIELD_NEXT_EVENT: u8 = 1;
pub const FIELD_WEATHER: u8 = 2;
pub const FIELD_NEXT_REMINDER: u8 = 3;
pub const FIELD_AGENTS: u8 = 4;
/// What was heard, as it was said. While translating it may carry `"interim"` (see [`takes_interim`]).
pub const FIELD_HEARD: u8 = 5;
pub const FIELD_RECENT_TITLE: u8 = 6;
pub const FIELD_RECENT_SUMMARY: u8 = 7;
pub const FIELD_LAST_QUESTION: u8 = 8;
pub const FIELD_LAST_ANSWER: u8 = 9;
pub const FIELD_TODOS: u8 = 10;
/// List row: `title SEP due SEP tag`. The tag is six hex digits by which the phone knows that to-do
/// again whatever its place or its words (see [`TODO_LATE`]); an older Lens sends none.
pub const FIELD_TODO: u8 = 11;
/// List row: `when SEP title SEP summary`.
pub const FIELD_MEETING: u8 = 12;
/// The action items of meeting `index`. Sent after the meeting rows.
pub const FIELD_MEETING_ACTIONS: u8 = 13;
/// List row: `status SEP title SEP server`. The server is the name of the computer the agent runs on,
/// at most [`SERVER_BYTES`] bytes; the title may begin with it and `: `, for glasses from before there
/// were tabs, which ignore the third part. An older Lens sends none.
pub const FIELD_AGENT: u8 = 14;
pub const SERVER_BYTES: usize = 40;
/// What agent `index` last said. Sent when the wearer opens that agent.
pub const FIELD_AGENT_REPLY: u8 = 15;
/// Dictated text waiting for the wearer to send or discard.
pub const FIELD_DRAFT: u8 = 16;
/// One line from the phone about what it is doing or what went wrong.
pub const FIELD_STATUS: u8 = 17;
/// `idle`, `listening`, `thinking` or `translating`: what the phone's microphone is doing.
pub const FIELD_VOICE: u8 = 18;
/// The newest translation. It may carry `"interim":1` while its sentence is still being said.
pub const FIELD_TRANSLATION: u8 = 19;
/// The one-press answers offered for an agent, separated by [`SEPARATOR`].
pub const FIELD_QUICK_REPLIES: u8 = 20;
/// What Lens is doing, for the top line: `REC 12m - Standup`, `LISTENING 2h`, or empty.
pub const FIELD_MODE: u8 = 21;
pub const FIELD_TALLY: u8 = 22;
/// The newest thing worth reading (a fresh note, write-up or answer), or empty.
pub const FIELD_HIGHLIGHT: u8 = 23;
/// One line of an agent's terminal output: a list, newest line last.
pub const FIELD_AGENT_OUTPUT: u8 = 24;
/// Driving directions, parts separated by 0x1F: distance to the turn, the instruction, the trip
/// totals, the turn after, the destination, and the manoeuvre (`left`, `right`, `straight`,
/// `uturn`, `arrive`, `roundabout`). Empty when no route is running. On foot only, a seventh
/// part: the bearing of the way to go, whole degrees from true north (0 to 359), which the
/// dashboard sets against the compass's heading to turn its arrow. The eighth is how they travel:
/// `w` on foot, or `d` in a car with the speed right after it (`d42 mph`, `d-- mph` when it is not
/// known), which is left out unless the glasses said that it can be seen. The tenth is the
/// manoeuvre more exactly, in one to three letters; `turns.rs` of the dashboard says which.
///
/// With no route, `map` in place of the manoeuvre is the map of the streets around the wearer, for
/// the Navigation page: the second part is the street they are on, or, with an empty pose, why
/// there is no map; the first is how they travel, as above; the others are empty. Sent only to glasses that ask for it (the action `map`).
pub const FIELD_NAV: u8 = 25;
/// Where the wearer is on the map and which way they face, as eight hex digits `xxyyccss`:
/// x east and y north in 5 m steps from the map's anchor, offset by 128, then the cosine and sine
/// of the compass heading times 127 as signed bytes; both 0, on the map with no route, when the
/// phone does not know which way they go.
pub const FIELD_NAV_POSE: u8 = 26;
/// The route near the anchor: hex `xxyy` per point, same units as the pose.
pub const FIELD_NAV_ROUTE: u8 = 27;
/// The bends of the road ahead on the route, for the driving display: the nearest first, two at
/// most, parts separated by [`SEPARATOR`]. Each is `l` or `r`, how sharp it is (`1` to `3`), a space and how
/// far it is in the phone's words: `r3 300 ft`. Sent only while that display is in front.
pub const FIELD_NAV_AHEAD: u8 = 60;
/// Places marked on the map of the Navigation page, eight at most, the nearest first, five characters each: `f` petrol, `e` a
/// charger, `h` a hospital or `t` a railway station, and where, as a point of [`FIELD_NAV_ROUTE`].
pub const FIELD_NAV_MARKS: u8 = 62;
/// What a search for a place from the Navigation page found: a heading, and then up to
/// [`crate::dashboard_wire::PLACES`] places, the nearest first, with how far each is: `0.4 mi Shell`. With the heading alone it says
/// what the phone is doing, or why there are none.
pub const FIELD_NAV_NEAR: u8 = 61;
pub const PLACES: usize = 6;
/// One road near the anchor: a list. Each row is a digit for how big the road is (0 biggest),
/// then hex `xxyy` per point.
pub const FIELD_NAV_ROAD: u8 = 28;
/// The apps whose phone notifications are shown: a list of `identifier␟name`, where the
/// identifier `*` stands for every app not listed. An empty list turns notifications off.
pub const FIELD_NOTIFY_APP: u8 = 29;

/// Today's timed calendar entries, one a line: `start end leave title`, the first three in
/// minutes after midnight, `leave` (when to set off) being `-` when there is no journey.
pub const FIELD_AGENDA: u8 = 30;
/// Rain in the coming hour: the minute after midnight it was forecast at, a space, then twelve
/// digits `0`-`9`, how hard it rains in each five minutes from then. Empty when none is due.
pub const FIELD_RAIN: u8 = 31;
/// Sunset today, in minutes after midnight.
pub const FIELD_SUN: u8 = 32;

/// The town the weather is for.
pub const FIELD_PLACE: u8 = 33;

/// One new line for the Live page, parts separated by [`SEPARATOR`]: a sequence number 0-255
/// that goes up by one a line, the kind (`h` heard, `c` a card, `t` a task, `r` a reminder), the
/// phone's time of day in seconds, and the words. The glasses add it to the lines they keep; one
/// with the sequence number and time of the line before is a repeat and is ignored. Empty forgets
/// every line.
pub const FIELD_LIVE: u8 = 34;

/// The minute after midnight, on the phone's clock, until which the phone keeps and sends nothing
/// it hears. Empty when it is not paused. The glasses count down to it by their own clock.
pub const FIELD_PAUSE: u8 = 35;
/// What agent `index` is waiting on the wearer for, parts separated by [`SEPARATOR`]: a number
/// 0-63 the phone gives it, which comes back with the answer; the answers that can be given, of
/// `yes`, `continue`, `no` and `stop`, with commas between; and the command or question itself,
/// at most [`NEEDS_BYTES`] bytes. Empty when the agent is waiting on nothing.
pub const FIELD_AGENT_NEEDS: u8 = 36;
pub const NEEDS_BYTES: usize = 240;
/// The timers running on the phone, at most three and at most [`TIMERS_BYTES`] bytes: the phone's
/// time of day in seconds as it sends this, then for each timer a [`SEPARATOR`], the time of day
/// in seconds at which it ends, a space, and what it is for ("pasta", or "10 min" when it was
/// given no name). `52203␟52803 pasta␟53100 5 min`. Both times are the phone's, so the glasses
/// need not agree with it about the time: they take the difference as what is left of each timer
/// and count that down by their own clock. An end at or before the time sent is a day later; the
/// phone leaves out a timer that is over. Empty when none is running.
pub const FIELD_TIMERS: u8 = 37;
pub const TIMERS_BYTES: usize = 48;
pub const MAX_TIMERS: usize = 3;
/// Whether there are coding agents to show: `1`, or `0` when the phone works without a relay or
/// the relay has no program that runs them. It says what can be, not whether any agent runs now.
/// The glasses save it, and have the Agents page in their app menu only after a `1`.
pub const FIELD_HAS_AGENTS: u8 = 38;
/// What on this board the phone can no longer vouch for, in words for the lens, parts separated by
/// [`SEPARATOR`]: the calendar, then the to-dos. `Calendar: no access␟`, `␟Reminders: not up to date`.
/// Empty when all of it is as it should be.
pub const FIELD_STALE: u8 = 39;
/// Where the next event is: the minute it starts, as in `agenda`, a space, and the place. Or empty.
pub const FIELD_EVENT_PLACE: u8 = 40;
/// How old what the phone last sent is, in whole minutes by the phone's own knowledge, spaces
/// between: the weather, the calendar, the to-dos, the agents, the phone's battery. `-` says
/// nothing about one. Sent after what changed was sent, and every few minutes when nothing did:
/// the other fields are sent only when they change, so without this the glasses could not tell
/// "still so" from "not asked". The glasses count on from there by their own clock.
pub const FIELD_FRESH: u8 = 45;

/// The phone has a moment the wearer marked: its name, as [`encode_mark`] gave it, in digits. The
/// glasses then let it go and send the next. Not something to show.
pub const FIELD_MARKED: u8 = 41;

/// The ready replies for the reply menu that is open, parts separated by [`SEPARATOR`]: the number
/// the glasses gave when they asked for them (`arg` of `replyOpen`), then one to [`MAX_REPLIES`]
/// replies of at most [`REPLY_BYTES`] bytes. They are shown and not saved.
pub const FIELD_REPLIES: u8 = 46;
pub const MAX_REPLIES: usize = 3;
pub const REPLY_BYTES: usize = 40;
/// What became of a reply, parts separated by [`SEPARATOR`]: the same number, and the words for the
/// lens. The phone says that a reply was sent only when it was told so by what sent it.
pub const FIELD_REPLIED: u8 = 47;

/// The short to-dos that can be added on the glasses without the phone, set up in Lens: `1`, then for
/// each a [`SEPARATOR`] and its title, at most [`QUICK_ITEM_BYTES`] bytes; at most [`MAX_QUICK`].
/// `1` alone: none, and only "Remind me later" is offered. Empty: this Lens or its owner wants no
/// adding on the glasses. A Lens from before it sends nothing.
pub const FIELD_TODO_QUICK: u8 = 50;
pub const MAX_QUICK: usize = 6;
pub const QUICK_ITEM_BYTES: usize = 20;
pub const QUICK_BYTES: usize = 1 + MAX_QUICK * (QUICK_ITEM_BYTES + 1);
/// The phone has made the to-do added on the glasses by this name (see [`encode_add`]), in digits.
/// The glasses then let it go and tell of the next.
pub const FIELD_TODO_ADDED: u8 = 51;

/// The data cards set up in Lens, [`DATA_CARDS`] of them in order, three parts each with a
/// [`SEPARATOR`] between all parts: for how many minutes from now the value holds good (0: it is old
/// already), the label, and the value. A label of nothing: that card is not set up. A value of
/// nothing: none has come yet. Sent again every few minutes, the same or not, so that a card is
/// old by itself when the phone falls silent. At most [`DATA_BYTES`] bytes.
pub const FIELD_DATA_CARDS: u8 = 52;
pub const DATA_CARDS: usize = 3;
pub const DATA_LABEL_BYTES: usize = 16;
pub const DATA_VALUE_BYTES: usize = 20;
pub const DATA_BYTES: usize = DATA_CARDS * (4 + DATA_LABEL_BYTES + DATA_VALUE_BYTES + 3) - 1;

const NAMES: [(&str, u8); 50] = [
    ("nextEvent", FIELD_NEXT_EVENT),
    ("weather", FIELD_WEATHER),
    ("nextReminder", FIELD_NEXT_REMINDER),
    ("agents", FIELD_AGENTS),
    ("heard", FIELD_HEARD),
    ("recentTitle", FIELD_RECENT_TITLE),
    ("recentSummary", FIELD_RECENT_SUMMARY),
    ("lastQuestion", FIELD_LAST_QUESTION),
    ("lastAnswer", FIELD_LAST_ANSWER),
    ("todos", FIELD_TODOS),
    ("todo", FIELD_TODO),
    ("meeting", FIELD_MEETING),
    ("meetingActions", FIELD_MEETING_ACTIONS),
    ("agent", FIELD_AGENT),
    ("agentReply", FIELD_AGENT_REPLY),
    ("draft", FIELD_DRAFT),
    ("status", FIELD_STATUS),
    ("voice", FIELD_VOICE),
    ("translation", FIELD_TRANSLATION),
    ("quickReplies", FIELD_QUICK_REPLIES),
    ("mode", FIELD_MODE),
    ("tally", FIELD_TALLY),
    ("highlight", FIELD_HIGHLIGHT),
    ("agentOutput", FIELD_AGENT_OUTPUT),
    ("nav", FIELD_NAV),
    ("navPose", FIELD_NAV_POSE),
    ("navRoute", FIELD_NAV_ROUTE),
    ("navRoad", FIELD_NAV_ROAD),
    ("navAhead", FIELD_NAV_AHEAD),
    ("navMarks", FIELD_NAV_MARKS),
    ("navNear", FIELD_NAV_NEAR),
    ("notifyApp", FIELD_NOTIFY_APP),
    ("agenda", FIELD_AGENDA),
    ("rain", FIELD_RAIN),
    ("sun", FIELD_SUN),
    ("place", FIELD_PLACE),
    ("live", FIELD_LIVE),
    ("pause", FIELD_PAUSE),
    ("agentNeeds", FIELD_AGENT_NEEDS),
    ("timers", FIELD_TIMERS),
    ("hasAgents", FIELD_HAS_AGENTS),
    ("stale", FIELD_STALE),
    ("eventPlace", FIELD_EVENT_PLACE),
    ("marked", FIELD_MARKED),
    ("fresh", FIELD_FRESH),
    ("replies", FIELD_REPLIES),
    ("replied", FIELD_REPLIED),
    ("todoQuick", FIELD_TODO_QUICK),
    ("todoAdded", FIELD_TODO_ADDED),
    ("dataCards", FIELD_DATA_CARDS),
];

pub fn field_id(name: &str) -> Option<u8> {
    NAMES.iter().find(|(known, _)| *known == name).map(|(_, id)| *id)
}

pub fn field_name(id: u8) -> Option<&'static str> {
    NAMES.iter().find(|(_, known)| *known == id).map(|(name, _)| *name)
}

/// Fields that are addressed by `index` and so must carry one.
pub const fn is_indexed(field: u8) -> bool {
    matches!(
        field,
        FIELD_TODO | FIELD_MEETING | FIELD_MEETING_ACTIONS | FIELD_AGENT | FIELD_AGENT_REPLY | FIELD_AGENT_OUTPUT | FIELD_NAV_ROAD | FIELD_NOTIFY_APP | FIELD_AGENT_NEEDS
    )
}

/// Plain fields that may say how far along they are, as `"interim":N` beside the field's name: 1 is
/// still being said and will change, 2 (only [`FIELD_HEARD`]) is a whole sentence whose translation
/// is still to come. Left out, as an older Lens does, it is finished. Older firmware does not look
/// at it. It is handed on in the place of a list row's `index`.
pub const fn takes_interim(field: u8) -> bool {
    matches!(field, FIELD_HEARD | FIELD_TRANSLATION)
}

/// The action for a to-do ticked off while the phone was away: `index`, `rev` and `arg` are the three
/// bytes of its tag, highest first, and no place in a list. The phone answers it with its list.
pub const TODO_LATE: &str = "todoLate";

/// The payload of a kind 7 frame, ready for `Business::AppUpdate`.
pub fn encode_action(
    action: &str,
    index: u8,
    rev: u8,
    arg: u8,
    out: &mut [u8],
) -> Result<usize, RnLinkError> {
    let mut json = String::<96>::new();
    write!(
        json,
        "{{\"action\":\"{}\",\"index\":{},\"rev\":{},\"arg\":{}}}",
        action, index, rev, arg
    )
    .map_err(|_| RnLinkError::BufferTooSmall)?;
    rnlink::encode_envelope(KIND_ACTION, json.as_bytes(), &[], out)
}

/// The payload of a kind 7 frame for a moment the wearer marked: `at`, its name (seconds from the
/// start of 2020 on the glasses' clock), and `age`, how many seconds ago it was, left out when
/// that is not known. It is sent again, after each connection, until [`FIELD_MARKED`] names it.
pub fn encode_mark(at: u32, age_s: Option<u32>, out: &mut [u8]) -> Result<usize, RnLinkError> {
    let mut json = String::<96>::new();
    let wrote = write!(json, "{{\"action\":\"mark\",\"index\":0,\"rev\":0,\"arg\":0,\"at\":{}", at)
        .and_then(|()| age_s.map_or(Ok(()), |age| write!(json, ",\"age\":{}", age)))
        .and_then(|()| json.write_str("}"));
    wrote.map_err(|_| RnLinkError::BufferTooSmall)?;
    rnlink::encode_envelope(KIND_ACTION, json.as_bytes(), &[], out)
}

/// The payload of a kind 7 frame for a reply the wearer chose: `index` of the replies the phone gave
/// under the number `tag`, and as the data of the envelope whose it answers, `app SEP title`, just as
/// the phone's own notification service wrote them. Without a title it names nobody for certain.
/// `group`: it was said to a group.
pub fn encode_reply(index: u8, tag: u8, group: bool, whose: &str, out: &mut [u8]) -> Result<usize, RnLinkError> {
    let mut json = String::<96>::new();
    write!(json, "{{\"action\":\"reply\",\"index\":{},\"rev\":0,\"arg\":{},\"group\":{}}}", index, tag, group as u8).map_err(|_| RnLinkError::BufferTooSmall)?;
    rnlink::encode_envelope(KIND_ACTION, json.as_bytes(), whose.as_bytes(), out)
}

/// How both sides know a quick item by its title: 24 bits, never 0, which is "Remind me later".
pub fn quick_tag(title: &str) -> u32 {
    let hash = title.bytes().fold(0x811C_9DC5u32, |hash, byte| (hash ^ byte as u32).wrapping_mul(0x0100_0193));
    ((hash >> 24) ^ (hash & 0xFF_FFFF)).max(1)
}

/// The payload of a kind 7 frame for a to-do added on the glasses: `index`, `rev` and `arg` are the
/// three bytes of its [`quick_tag`], highest first, and `at` is when, in seconds from the start of
/// 2020 on the glasses' clock, which is its name too. It is sent again, after each connection, until
/// [`FIELD_TODO_ADDED`] names it.
pub fn encode_add(tag: u32, at: u32, out: &mut [u8]) -> Result<usize, RnLinkError> {
    let [_, index, rev, arg] = tag.to_be_bytes();
    let mut json = String::<96>::new();
    write!(json, "{{\"action\":\"todoAdd\",\"index\":{index},\"rev\":{rev},\"arg\":{arg},\"at\":{at}}}").map_err(|_| RnLinkError::BufferTooSmall)?;
    rnlink::encode_envelope(KIND_ACTION, json.as_bytes(), &[], out)
}

/// The name in a [`FIELD_MARKED`] or a [`FIELD_TODO_ADDED`].
pub fn marked(value: &[u8]) -> Option<u32> {
    core::str::from_utf8(value).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_has_one_name_and_one_number() {
        for (name, id) in NAMES {
            assert_eq!(field_id(name), Some(id));
            assert_eq!(field_name(id), Some(name));
        }
        assert_eq!(field_id("nope"), None);
    }

    #[test]
    fn an_action_is_a_kind_7_envelope_with_no_data() {
        let mut out = [0u8; 128];
        let len = encode_action("todoDone", 3, 200, 0, &mut out).unwrap();
        let envelope = rnlink::decode_envelope(&out[..len]).unwrap();
        assert_eq!(envelope.kind, KIND_ACTION);
        assert_eq!(
            envelope.meta_json,
            br#"{"action":"todoDone","index":3,"rev":200,"arg":0}"#
        );
        assert!(envelope.binary.is_empty());
    }

    #[test]
    fn a_mark_says_when_it_was_and_how_long_ago() {
        let mut out = [0u8; 128];
        let len = encode_mark(220_500_000, Some(7), &mut out).unwrap();
        let envelope = rnlink::decode_envelope(&out[..len]).unwrap();
        assert_eq!((envelope.kind, envelope.meta_json), (KIND_ACTION, br#"{"action":"mark","index":0,"rev":0,"arg":0,"at":220500000,"age":7}"#.as_slice()));
        let len = encode_mark(5, None, &mut out).unwrap();
        assert_eq!(rnlink::decode_envelope(&out[..len]).unwrap().meta_json, br#"{"action":"mark","index":0,"rev":0,"arg":0,"at":5}"#);
        assert!(encode_mark(u32::MAX, Some(u32::MAX), &mut out).unwrap() <= 128);
        assert_eq!((marked(b"220500000"), marked(b""), marked(b"x")), (Some(220_500_000), None, None));
    }

    #[test]
    fn a_reply_says_which_and_to_whom_and_fits_the_send_buffer() {
        let mut out = [0u8; 256];
        let len = encode_reply(2, 7, true, "com.apple.MobileSMS\u{1f}Zoë ❤", &mut out).unwrap();
        let envelope = rnlink::decode_envelope(&out[..len]).unwrap();
        assert_eq!((envelope.kind, envelope.meta_json), (KIND_ACTION, br#"{"action":"reply","index":2,"rev":0,"arg":7,"group":1}"#.as_slice()));
        assert_eq!(envelope.binary, "com.apple.MobileSMS\u{1f}Zoë ❤".as_bytes());
        let longest = "a".repeat(crate::ancs::APP_BYTES + 1 + crate::ancs::TITLE_BYTES);
        assert!(encode_reply(255, 255, false, &longest, &mut out).unwrap() <= 224);
    }

    #[test]
    fn an_added_to_do_says_which_and_when() {
        let mut out = [0u8; 128];
        let len = encode_add(0x0A0B0C, 220_500_000, &mut out).unwrap();
        assert_eq!(rnlink::decode_envelope(&out[..len]).unwrap().meta_json, br#"{"action":"todoAdd","index":10,"rev":11,"arg":12,"at":220500000}"#);
        assert!(encode_add(0xFF_FFFF, u32::MAX, &mut out).is_ok());
        // The same numbers as in Lens's `QuickItems`.
        assert_eq!((quick_tag("Milk"), quick_tag("Call back")), (0x6F_A42D, 0x10_C0A2));
    }

    #[test]
    fn the_longest_action_fits_the_firmware_send_buffer() {
        let mut out = [0u8; 128];
        assert!(encode_action("stopListening", 255, 255, 255, &mut out).unwrap() <= 96);
    }
}
