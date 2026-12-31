//! The teleprompter's messages: `[1, 7, op, ..]` in the payload of the application channel;
//! numbers are little-endian.
//!
//! These go to the open page and come from it. The ones that carry the scripts themselves (`op`
//! 1 to 4 and `0x81`, `0x82`) are taken before them, by the teleprompter's desk
//! (`io_local_app_prompter::desk`, which lists them).
//!
//! ```text
//! 5 Show   slot run       open script 1..8 on the display; run 1: it begins to scroll 3 s later
//! 6 Run    on             go on, or pause
//! 7 Place  slot word:2    the wearer has reached this word (counted from 0): the page glides there
//! 8 Follow slot how word:2 pace    following the wearer's voice, see [`Follow`]. Slot 0 only asks for
//!                         `Where`. Firmware from before it takes it for nothing.
//!
//! 0x83 Where  slot flags wpm:2 word:2    from the glasses, when something changes: the script that
//!                         is open (0: none any more), 1 it scrolls, 2 it is at its end, 4 it follows
//!                         the voice, the speed, the first word of the line being read
//! ```

use crate::wire::{ProtoError, Reader, Writer};

pub const APP_TAG_PROMPTER: u8 = 0x07;

pub const SHOW: u8 = 5;
pub const RUN: u8 = 6;
pub const PLACE: u8 = 7;
pub const FOLLOW: u8 = 8;
pub const WHERE: u8 = 0x83;

/// What the phone says of following the voice. Whether the page does follow is the wearer's choice:
/// only `Begin` starts it from the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Follow {
    /// It cannot, or not any more.
    Off = 0,
    /// It can, and hears no word of the script now.
    Waits = 1,
    /// The wearer is reading, and says the word next.
    Hears = 2,
    /// It was picked on the phone.
    Begin = 3,
    /// The last word has been said, or nothing for long: by hand from here. It can still.
    Done = 4,
    /// It cannot, because listening is paused.
    Paused = 5,
    /// The wearer has stopped speaking, and `word` would be next. One line at a time, a line of which
    /// only that last word was not made out counts as said.
    Rests = 6,
}

/// Added to `how`: the script is shown one line at a time.
const LINES: u8 = 0x80;

impl Follow {
    const ALL: [Self; 7] = [Self::Off, Self::Waits, Self::Hears, Self::Begin, Self::Done, Self::Paused, Self::Rests];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrompterMessage {
    Show { slot: u8, run: bool },
    Run(bool),
    Place { slot: u8, word: u16 },
    /// `word` counts with `Hears` and `Rests`, `pace` (words a minute, 0 not known) with `Hears`.
    /// `lines`: one line at a time, and not the scrolling page.
    Follow { slot: u8, how: Follow, lines: bool, word: u16, pace: u8 },
}

impl PrompterMessage {
    pub(crate) fn encode_body(&self, w: &mut Writer<'_>) -> Result<(), ProtoError> {
        match *self {
            Self::Show { slot, run } => {
                w.write_u8(SHOW)?;
                w.write_u8(slot)?;
                w.write_bool(run)
            }
            Self::Run(on) => {
                w.write_u8(RUN)?;
                w.write_bool(on)
            }
            Self::Place { slot, word } => {
                w.write_u8(PLACE)?;
                w.write_u8(slot)?;
                w.write_u16(word)
            }
            Self::Follow { slot, how, lines, word, pace } => {
                w.write_u8(FOLLOW)?;
                w.write_u8(slot)?;
                w.write_u8(how as u8 | if lines { LINES } else { 0 })?;
                w.write_u16(word)?;
                w.write_u8(pace)
            }
        }
    }

    pub(crate) fn decode_body(r: &mut Reader<'_>) -> Result<Self, ProtoError> {
        Ok(match r.read_u8()? {
            SHOW => Self::Show { slot: r.read_u8()?, run: r.read_bool()? },
            RUN => Self::Run(r.read_bool()?),
            PLACE => Self::Place { slot: r.read_u8()?, word: r.read_u16()? },
            FOLLOW => {
                let (slot, how) = (r.read_u8()?, r.read_u8()?);
                let lines = how & LINES != 0;
                let how = *Follow::ALL.get((how & !LINES) as usize).ok_or(ProtoError::InvalidTag)?;
                Self::Follow { slot, how, lines, word: r.read_u16()?, pace: r.read_u8()? }
            }
            _ => return Err(ProtoError::InvalidTag),
        })
    }
}

/// What the open page tells the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrompterWhere {
    pub slot: u8,
    pub running: bool,
    pub ended: bool,
    pub following: bool,
    pub wpm: u16,
    pub word: u16,
}

impl PrompterWhere {
    pub fn encode(&self) -> [u8; 9] {
        let (speed, word) = (self.wpm.to_le_bytes(), self.word.to_le_bytes());
        let flags = self.running as u8 | (self.ended as u8) << 1 | (self.following as u8) << 2;
        [crate::PROTOCOL_VERSION, APP_TAG_PROMPTER, WHERE, self.slot, flags, speed[0], speed[1], word[0], word[1]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppPayload;

    #[test]
    fn the_messages_are_as_lens_writes_them() {
        // `ios/Lens/Link/PrompterWire.swift` writes and reads these bytes.
        for (message, bytes) in [
            (PrompterMessage::Show { slot: 3, run: true }, &[1u8, 7, 5, 3, 1][..]),
            (PrompterMessage::Run(false), &[1, 7, 6, 0]),
            (PrompterMessage::Place { slot: 2, word: 0x0102 }, &[1, 7, 7, 2, 2, 1]),
            (PrompterMessage::Follow { slot: 2, how: Follow::Hears, lines: false, word: 0x0102, pace: 140 }, &[1, 7, 8, 2, 2, 2, 1, 140]),
            (PrompterMessage::Follow { slot: 2, how: Follow::Rests, lines: true, word: 9, pace: 0 }, &[1, 7, 8, 2, 0x86, 9, 0, 0]),
            (PrompterMessage::Follow { slot: 0, how: Follow::Paused, lines: false, word: 0, pace: 0 }, &[1, 7, 8, 0, 5, 0, 0, 0]),
        ] {
            let mut buf = [0u8; 16];
            let n = AppPayload::Prompter(message).encode(&mut buf).unwrap();
            assert_eq!(&buf[..n], bytes);
            assert_eq!(AppPayload::decode(bytes), Ok(AppPayload::Prompter(message)));
            assert!(AppPayload::decode(&bytes[..n - 1]).is_err());
        }
        assert!(AppPayload::decode(&[1, 7, 9, 0, 0]).is_err());
        assert!(AppPayload::decode(&[1, 7, 8, 1, 7, 0, 0, 0]).is_err());
        let place = PrompterWhere { slot: 2, running: true, ended: false, following: false, wpm: 300, word: 515 };
        assert_eq!(place.encode(), [1, 7, 0x83, 2, 1, 44, 1, 3, 2]);
        assert_eq!(PrompterWhere { running: false, following: true, ..place }.encode()[4], 4);
    }
}
