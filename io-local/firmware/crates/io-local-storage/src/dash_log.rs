//! The dashboards made in Lens, kept on the NAND chip.
//!
//! Blocks 996 to 999, next to the saved settings' four ([`crate::saved_log`]) and like them
//! taken out of the audio log's ring ([`crate::audio_log::AudioLog::retire_from`]). It works
//! the way the saved settings do. One block at a time is the store: page 0 is its header with
//! a sequence number that only grows, and every page after it is one record, a whole
//! dashboard, or word that a slot was emptied. A slot's newest record that checks is what is
//! in it. A record is programmed into a blank page and read back; until that is done the one
//! before it stands. When the block is full, what is current is copied into the next good
//! block of the four, erased for it first, and a last record says that the copy is whole: only
//! then does the new block count. A power cut at any moment leaves the old or the new, never a
//! mixture. The four blocks take turns, and a page is used once between two erases, so 63 saves
//! cost one erase.
//!
//! Looking erases and programs nothing. [`DashLog::put`] does at most one erase or one page
//! program a call, and says when there is more to do.
//!
//! After the eight dashboards come the teleprompter's places: one for its list of scripts and
//! [`TEXT_PAGES`] for pages of their text. They are records like the others, and move with them,
//! so a copy into the next block takes up to 44 pages and leaves 20. At the start only the heads of
//! the text pages are looked at: what is in them is checked when it is read, and a page being
//! written is one that the list does not name. A firmware from before them passes over
//! these records, and leaves them behind the first time it copies. The last place, for the to-do
//! list, came later still, in the same way.
//!
//! What a dashboard's bytes mean is not known here (`io-local-layout` checks them). A block
//! with the audio log's header is left alone until the audio log has erased it.

use crate::audio_log::{self, AudioChip, PAGE, PAGES};
use crate::saved_log::{DASH_FIRST, Reserve};
use io_local_layout::link::{self, Keep, NotKept};

/// Dashboards there is room for, and the most bytes in one.
pub const SLOTS: usize = 8;
pub const MAX_BYTES: usize = 1984;
/// Bytes in a name.
pub const NAME: usize = 20;
/// Pages of the teleprompter's scripts, and every place there is: the dashboards, the list of
/// scripts, those, and the to-do list.
pub const TEXT_PAGES: usize = 32;
pub const PLACES: usize = SLOTS + 1 + TEXT_PAGES + 1;
/// After those: the to-do list as the phone last sent it, and what waits to be told to the phone.
pub const TODO_LIST: u8 = PLACES as u8 - 1;
const BLOCKS: usize = crate::saved_log::RESERVE_BLOCKS;
const FIRST: u16 = DASH_FIRST;
const LAST: u16 = DASH_FIRST + BLOCKS as u16 - 1;

const _: () = assert!(FIRST == 996 && LAST == 999 && LAST < crate::saved_log::RESERVE_FIRST);
const _: () = assert!(HEAD + MAX_BYTES <= PAGE - 4);
// A block's copy: its header, every place, the record that makes it count, and room after that.
const _: () = assert!(PLACES + 2 + 10 <= PAGES as usize);

const BLOCK_MAGIC: u32 = 0x4244_534F; // "OSDB"
const RECORD_MAGIC: u32 = 0x5244_534F; // "OSDR"
const VERSION: u16 = 1;
const BLOCK_HEAD: usize = 20;
const HEAD: usize = 44;
const NONE: u8 = 0xFF;

const KIND_PUT: u8 = 1;
const KIND_EMPTY: u8 = 2;
/// The record that says a block's copy is whole; its length and checksum are the block's sequence.
const KIND_WHOLE: u8 = 3;

/// What is in a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub len: u16,
    pub crc: u32,
    /// Filled up with zeros.
    pub name: [u8; NAME],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// The block map has replaced it: never touched.
    Absent,
    Free,
    Ours,
    /// Holds sound: the audio log's until that has erased it.
    Audio,
    /// An erase or a program failed here in this boot.
    Bad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveError {
    /// Fewer than two of the four blocks can be used.
    TooFewBlocks,
    /// They could be, but for sound in them that the phone has not taken yet.
    OldSound,
    /// No block would take it.
    NoRoom,
    /// No such slot, or too long.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// Written and read back.
    Written,
    /// It is what is there already: nothing was written.
    Same,
    /// One step was done and there is more: call again with the same.
    More,
}

#[derive(Clone, Copy)]
struct Move {
    dest: u8,
    page: u8,
    at: u8,
    moved: [u8; PLACES],
}

pub struct DashLog {
    slot: [Slot; BLOCKS],
    sequence: [u32; BLOCKS],
    active: u8,
    /// The next blank page of the active block (64: full).
    next_page: u8,
    fails: u8,
    failing: bool,
    next_record: u32,
    /// Where each slot's record is in the active block (0: the slot is empty), and what it says.
    pages: [u8; PLACES],
    infos: [Info; PLACES],
    moving: Option<Move>,
    pub programs: u32,
    pub erases: u32,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn crc32(bytes: &[u8]) -> u32 {
    crate::factory::crc32(bytes)
}

fn block_header(page: &mut [u8; PAGE], sequence: u32) {
    page.fill(0);
    page[0..4].copy_from_slice(&BLOCK_MAGIC.to_le_bytes());
    page[4..8].copy_from_slice(&(VERSION as u32).to_le_bytes());
    page[8..12].copy_from_slice(&sequence.to_le_bytes());
    page[12..16].copy_from_slice(&(!sequence).to_le_bytes());
    let sum = crc32(&page[..BLOCK_HEAD - 4]);
    page[BLOCK_HEAD - 4..BLOCK_HEAD].copy_from_slice(&sum.to_le_bytes());
}

fn block_header_read(head: &[u8]) -> Option<u32> {
    let good = word(head, 0) == BLOCK_MAGIC && word(head, 4) == VERSION as u32 && word(head, 12) == !word(head, 8) && word(head, 16) == crc32(&head[..16]);
    good.then(|| word(head, 8))
}

/// Magic, version, slot, kind, sequence, length, the checksum of the bytes, the name, and a
/// checksum of all that; then the bytes.
fn record(page: &mut [u8; PAGE], slot: u8, kind: u8, sequence: u32, info: &Info, bytes: &[u8]) {
    page.fill(0);
    page[0..4].copy_from_slice(&RECORD_MAGIC.to_le_bytes());
    page[4..6].copy_from_slice(&VERSION.to_le_bytes());
    (page[6], page[7]) = (slot, kind);
    page[8..12].copy_from_slice(&sequence.to_le_bytes());
    page[12..14].copy_from_slice(&info.len.to_le_bytes());
    page[16..20].copy_from_slice(&info.crc.to_le_bytes());
    page[20..20 + NAME].copy_from_slice(&info.name);
    let sum = crc32(&page[..HEAD - 4]);
    page[HEAD - 4..HEAD].copy_from_slice(&sum.to_le_bytes());
    page[HEAD..HEAD + bytes.len()].copy_from_slice(bytes);
}

/// Whether these bytes (the first 20 of a block's first page, or more) are this store's header.
pub fn is_block_header(head: &[u8]) -> bool {
    head.len() >= BLOCK_HEAD && block_header_read(head).is_some()
}

enum Page {
    Blank,
    Spoiled,
    Record { slot: u8, kind: u8, sequence: u32, info: Info },
}

const EMPTY: Info = Info { len: 0, crc: 0, name: [0; NAME] };

impl DashLog {
    pub const fn new() -> Self {
        Self {
            slot: [Slot::Free; BLOCKS],
            sequence: [0; BLOCKS],
            active: NONE,
            next_page: PAGES as u8,
            fails: 0,
            failing: false,
            next_record: 1,
            pages: [0; PLACES],
            infos: [EMPTY; PLACES],
            moving: None,
            programs: 0,
            erases: 0,
        }
    }

    fn physical(at: u8, page: u8) -> Option<u32> {
        let block = FIRST + at as u16;
        (block <= LAST && (page as u32) < PAGES).then(|| block as u32 * PAGES + page as u32)
    }

    fn read_at<C: AudioChip + ?Sized>(chip: &mut C, at: u8, page: u8, col: usize, out: &mut [u8]) -> bool {
        Self::physical(at, page).is_some_and(|physical| chip.read(physical, col as u16, out).is_ok())
    }

    /// The bytes of a record, a piece at a time: whether they are what its checksum says.
    fn sound<C: AudioChip + ?Sized>(chip: &mut C, at: u8, page: u8, info: &Info, mut each: impl FnMut(usize, &[u8])) -> bool {
        let mut crc = !0u32;
        let mut piece = [0u8; 64];
        for from in (0..info.len as usize).step_by(piece.len()) {
            let part = &mut piece[..(info.len as usize - from).min(64)];
            if !Self::read_at(chip, at, page, HEAD + from, part) {
                return false;
            }
            for &byte in part.iter() {
                crc ^= byte as u32;
                for _ in 0..8 {
                    crc = crc >> 1 ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
                }
            }
            each(from, part);
        }
        !crc == info.crc
    }

    fn read_page<C: AudioChip + ?Sized>(chip: &mut C, at: u8, page: u8) -> Page {
        let mut head = [0u8; HEAD];
        if !Self::read_at(chip, at, page, 0, &mut head) {
            return Page::Spoiled;
        }
        if head.iter().all(|&byte| byte == 0xFF) {
            // A written page ends in zeros: one that lost its start only is not blank.
            let mut tail = [0u8; 4];
            let blank = Self::read_at(chip, at, page, PAGE - 4, &mut tail) && tail == [0xFF; 4];
            return if blank { Page::Blank } else { Page::Spoiled };
        }
        let mut info = Info { len: u16::from_le_bytes([head[12], head[13]]), crc: word(&head, 16), name: [0; NAME] };
        info.name.copy_from_slice(&head[20..20 + NAME]);
        let (slot, kind) = (head[6], head[7]);
        let good = word(&head, 0) == RECORD_MAGIC
            && head[4..6] == VERSION.to_le_bytes()
            && word(&head, HEAD - 4) == crc32(&head[..HEAD - 4])
            && match kind {
                KIND_PUT => {
                    (slot as usize) < PLACES
                        && (1..=MAX_BYTES).contains(&(info.len as usize))
                        && (slot as usize > SLOTS || Self::sound(chip, at, page, &info, |_, _| {}))
                }
                KIND_EMPTY => (slot as usize) < PLACES,
                KIND_WHOLE => true,
                _ => false,
            };
        if good { Page::Record { slot, kind, sequence: word(&head, 8), info } } else { Page::Spoiled }
    }

    fn look<C: AudioChip + ?Sized>(chip: &mut C, at: u8) -> (Slot, u32) {
        let mut head = [0u8; audio_log::HEADER];
        if !Self::read_at(chip, at, 0, 0, &mut head) {
            (Slot::Free, 0)
        } else if audio_log::is_header(&head) {
            (Slot::Audio, 0)
        } else if let Some(sequence) = block_header_read(&head) {
            (Slot::Ours, sequence)
        } else {
            (Slot::Free, 0)
        }
    }

    /// Reads a block's records. `None`: its copy was cut short. Otherwise its first blank page.
    fn read_block<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8) -> Option<u8> {
        (self.pages, self.infos) = ([0; PLACES], [EMPTY; PLACES]);
        let mut whole = false;
        let mut page = 1;
        while (page as u32) < PAGES {
            match Self::read_page(chip, at, page) {
                Page::Blank => break,
                Page::Spoiled => {}
                Page::Record { slot, kind, sequence, info } => {
                    self.next_record = self.next_record.max(sequence.saturating_add(1));
                    match kind {
                        KIND_WHOLE => whole |= info.crc == self.sequence[at as usize],
                        KIND_PUT => (self.pages[slot as usize], self.infos[slot as usize]) = (page, info),
                        _ => (self.pages[slot as usize], self.infos[slot as usize]) = (0, EMPTY),
                    }
                }
            }
            page += 1;
        }
        whole.then_some(page)
    }

    /// Finds the store. Reads only.
    pub fn mount<C: AudioChip + ?Sized>(&mut self, chip: &mut C, reserve: Reserve) {
        let bad = self.slot.map(|slot| slot == Slot::Bad);
        *self = Self::new();
        for at in 0..BLOCKS {
            if !reserve.usable[at] {
                self.slot[at] = Slot::Absent;
            } else if reserve.held[at] {
                self.slot[at] = Slot::Audio;
            } else if bad[at] {
                self.slot[at] = Slot::Bad;
            } else {
                (self.slot[at], self.sequence[at]) = Self::look(chip, at as u8);
            }
        }
        while let Some(at) = (0..BLOCKS).filter(|&at| self.slot[at] == Slot::Ours).max_by_key(|&at| self.sequence[at]) {
            if let Some(next_page) = self.read_block(chip, at as u8) {
                (self.active, self.next_page) = (at as u8, next_page);
                return;
            }
            self.slot[at] = Slot::Free;
        }
        (self.pages, self.infos) = ([0; PLACES], [EMPTY; PLACES]);
    }

    /// Whether there is anything to store in.
    pub fn available(&self) -> Result<(), SaveError> {
        let count = |want: &[Slot]| self.slot.iter().filter(|slot| want.contains(slot)).count();
        let good = count(&[Slot::Free, Slot::Ours]);
        if good >= 2 {
            Ok(())
        } else if good + count(&[Slot::Audio]) >= 2 {
            Err(SaveError::OldSound)
        } else {
            Err(SaveError::TooFewBlocks)
        }
    }

    pub fn info(&self, slot: u8) -> Option<Info> {
        let at = slot as usize;
        (at < PLACES && self.pages[at] != 0).then(|| self.infos[at])
    }

    /// The bytes of the dashboard in `slot`, into `out`: how many. `None`: there is none, or it
    /// cannot be read.
    pub fn read<C: AudioChip + ?Sized>(&self, chip: &mut C, slot: u8, out: &mut [u8; MAX_BYTES]) -> Option<usize> {
        let info = self.info(slot)?;
        let good = Self::sound(chip, self.active, self.pages[slot as usize], &info, |from, part| out[from..from + part.len()].copy_from_slice(part));
        good.then_some(info.len as usize)
    }

    /// Programs a page and reads it back whole.
    fn program<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8, page: u8, data: &[u8; PAGE]) -> bool {
        let Some(physical) = Self::physical(at, page) else { return false };
        self.programs += 1;
        if chip.program(physical, data).is_err() {
            return false;
        }
        let mut back = [0u8; 64];
        (0..PAGE).step_by(back.len()).all(|from| Self::read_at(chip, at, page, from, &mut back) && back == data[from..from + 64])
    }

    /// Puts a dashboard (its name and bytes) into `slot`, or with `None` empties it. At most
    /// one erase or one page program a call; [`Put::More`] means call again. `scratch` is a
    /// page to build in.
    pub fn put<C: AudioChip + ?Sized>(&mut self, chip: &mut C, reserve: Reserve, scratch: &mut [u8; PAGE], slot: u8, what: Option<(&str, &[u8])>) -> Result<Put, SaveError> {
        if slot as usize >= PLACES || what.is_some_and(|(name, bytes)| name.len() > NAME || bytes.is_empty() || bytes.len() > MAX_BYTES) {
            return Err(SaveError::Refused);
        }
        self.available()?;
        let info = what.map(|(name, bytes)| {
            let mut info = Info { len: bytes.len() as u16, crc: crc32(bytes), name: [0; NAME] };
            info.name[..name.len()].copy_from_slice(name.as_bytes());
            info
        });
        if self.info(slot) == info {
            return Ok(Put::Same);
        }
        if self.moving.is_some() {
            self.move_step(chip, scratch);
            return Ok(Put::More);
        }
        if self.active == NONE || self.next_page as u32 >= PAGES {
            return self.move_begin(chip, reserve).map(|()| Put::More);
        }
        let page = self.next_page;
        self.next_page += 1;
        let (kind, bytes) = what.map_or((KIND_EMPTY, &[][..]), |(_, bytes)| (KIND_PUT, bytes));
        record(scratch, slot, kind, self.next_record, &info.unwrap_or(EMPTY), bytes);
        if self.program(chip, self.active, page, scratch) {
            self.next_record += 1;
            self.fails = 0;
            self.pages[slot as usize] = if info.is_some() { page } else { 0 };
            self.infos[slot as usize] = info.unwrap_or(EMPTY);
            return Ok(Put::Written);
        }
        // The page is left behind. Twice running: the block is given up for the next one.
        self.fails += 1;
        if self.fails >= 2 {
            self.failing = true;
            self.next_page = PAGES as u8;
        }
        Ok(Put::More)
    }

    fn move_begin<C: AudioChip + ?Sized>(&mut self, chip: &mut C, reserve: Reserve) -> Result<(), SaveError> {
        let from = if self.active == NONE { BLOCKS - 1 } else { self.active as usize };
        for step in 1..=BLOCKS {
            let at = (from + step) % BLOCKS;
            if at as u8 == self.active || matches!(self.slot[at], Slot::Absent | Slot::Bad) {
                continue;
            }
            // Looked at again now: a block with sound in it is the audio log's until erased.
            if reserve.held[at] || Self::look(chip, at as u8).0 == Slot::Audio {
                self.slot[at] = Slot::Audio;
                continue;
            }
            self.erases += 1;
            if chip.erase(FIRST + at as u16).is_err() {
                self.slot[at] = Slot::Bad;
                return Ok(());
            }
            self.slot[at] = Slot::Free;
            self.moving = Some(Move { dest: at as u8, page: 0, at: 0, moved: [0; PLACES] });
            return Ok(());
        }
        Err(self.available().err().unwrap_or(SaveError::NoRoom))
    }

    /// One page of the copy: the header, a dashboard, or the last record that makes it count.
    fn move_step<C: AudioChip + ?Sized>(&mut self, chip: &mut C, scratch: &mut [u8; PAGE]) {
        let Some(mut moving) = self.moving.take() else { return };
        let dest = moving.dest;
        let sequence = if self.active == NONE { 1 } else { self.sequence[self.active as usize].saturating_add(1) };
        while (moving.at as usize) < PLACES && self.pages[moving.at as usize] == 0 {
            moving.at += 1;
        }
        let written = if moving.page == 0 {
            block_header(scratch, sequence);
            self.program(chip, dest, 0, scratch)
        } else if (moving.at as usize) < PLACES {
            let at = moving.at as usize;
            moving.at += 1;
            let info = self.infos[at];
            record(scratch, at as u8, KIND_PUT, self.next_record, &info, &[]);
            if !Self::sound(chip, self.active, self.pages[at], &info, |from, part| scratch[HEAD + from..HEAD + from + part.len()].copy_from_slice(part)) {
                // It no longer reads: there is nothing to copy, and no page is used.
                self.moving = Some(moving);
                return;
            }
            self.next_record += 1;
            moving.moved[at] = moving.page;
            self.program(chip, dest, moving.page, scratch)
        } else {
            record(scratch, 0, KIND_WHOLE, self.next_record, &Info { crc: sequence, ..EMPTY }, &[]);
            self.next_record += 1;
            if !self.program(chip, dest, moving.page, scratch) {
                self.slot[dest as usize] = Slot::Bad;
                return;
            }
            // The new block counts from here. The old one is not written to: it is older.
            if self.active != NONE && self.failing {
                self.slot[self.active as usize] = Slot::Bad;
            }
            self.pages = moving.moved;
            for at in 0..PLACES {
                if self.pages[at] == 0 {
                    self.infos[at] = EMPTY;
                }
            }
            self.slot[dest as usize] = Slot::Ours;
            self.sequence[dest as usize] = sequence;
            (self.active, self.next_page, self.fails, self.failing) = (dest, moving.page + 1, 0, false);
            return;
        };
        if written {
            moving.page += 1;
            self.moving = Some(moving);
        } else {
            self.slot[dest as usize] = Slot::Bad;
        }
    }
}

/// The store with the chip in reach, as the desk that takes the phone's messages wants it.
pub struct Shelf<'a> {
    pub log: &'a mut DashLog,
    pub chip: &'a mut dyn AudioChip,
    pub reserve: Reserve,
    pub scratch: &'a mut [u8; PAGE],
}

impl Keep for Shelf<'_> {
    fn info(&mut self, slot: u8) -> link::Info {
        self.log.info(slot).map_or(link::Info::EMPTY, |info| link::Info { len: info.len, crc: info.crc, name: info.name })
    }

    fn read(&mut self, slot: u8, out: &mut [u8; MAX_BYTES]) -> Option<usize> {
        self.log.read(self.chip, slot, out)
    }

    fn put(&mut self, slot: u8, what: Option<(&str, &[u8])>) -> Result<bool, NotKept> {
        // There was no store: the audio log may have let go of a block since.
        if self.log.available().is_err() {
            self.log.mount(self.chip, self.reserve);
        }
        match self.log.put(self.chip, self.reserve, self.scratch, slot, what) {
            Ok(put) => Ok(put != Put::More),
            Err(SaveError::OldSound) => Err(NotKept::OldSound),
            Err(_) => Err(NotKept::Never),
        }
    }
}

const _: () = assert!(SLOTS == link::SLOTS && MAX_BYTES == io_local_layout::MAX_BYTES && NAME == io_local_layout::NAME);

#[cfg(test)]
mod tests;
