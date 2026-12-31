//! A few settings kept on the NAND chip, so they are still there after a restart.
//!
//! The last four blocks of stock's data partition (1000 to 1003) are set aside for this and
//! taken out of the audio log's ring ([`crate::audio_log::AudioLog::retire_from`]), so the two
//! never write the same block. The numbers are made here, from the one pair of limits every
//! erase and program is already checked against (`nand::AUDIO_FIRST_BLOCK..=AUDIO_LAST_BLOCK`),
//! and nowhere else.
//!
//! One block at a time is the store. Page 0 is its header (a sequence number that only grows);
//! every page after it is one record: a key, a value of up to 64 bytes, and a checksum. A
//! setting is changed by writing a new record in the next blank page; the newest record of a
//! key that checks is its value. When the block is full, what is still current is copied into
//! the next good block of the four (erased for it first), and a last record there says the
//! copy is whole. Only then does the new block count: it has the higher sequence number, and
//! nothing is ever written to the old one to say so. A power cut at any moment therefore
//! leaves either the old block untouched or the new one whole.
//!
//! Nothing is erased or programmed by looking ([`SavedLog::mount`] and [`SavedLog::get`] only
//! read). [`SavedLog::put`] does at most one erase or one page program a call, and says when it
//! has more to do, so nothing else on the glasses waits for more than that.
//!
//! A block of the four that still carries the audio log's header (written by firmware from
//! before the four were set aside) is left alone until the audio log has erased it: its sound
//! is unloaded first. A block the block map has replaced is never touched; one whose erase or
//! program fails is left for the rest of this boot. With fewer than two blocks to use there is
//! no store, and whoever asks gets their own default.

use crate::audio_log::{self, AudioChip, PAGE, PAGES};
use crate::nand;

/// Blocks set aside, at the end of the region the audio store may write.
pub const RESERVE_BLOCKS: usize = 4;
/// The first and last of them.
pub const RESERVE_FIRST: u16 = (nand::AUDIO_LAST_BLOCK + 1 - RESERVE_BLOCKS as u32) as u16;
pub const RESERVE_LAST: u16 = nand::AUDIO_LAST_BLOCK as u16;
/// The first of the four before them, which hold the dashboards made in Lens
/// ([`crate::dash_log`]); the audio log is taken out of those too, from here up.
pub const DASH_FIRST: u16 = RESERVE_FIRST - RESERVE_BLOCKS as u16;
/// The last block the audio log may still write.
pub const AUDIO_WRITE_LAST: u16 = DASH_FIRST - 1;

// The four are blocks 1000 to 1003, inside the region, with room left below for sound.
const _: () = assert!(RESERVE_FIRST == 1000 && RESERVE_LAST == 1003 && DASH_FIRST == 996 && AUDIO_WRITE_LAST == 995);
const _: () = assert!(RESERVE_FIRST as u32 > nand::AUDIO_FIRST_BLOCK + 16 && RESERVE_LAST as u32 <= nand::AUDIO_LAST_BLOCK);

/// Most bytes in a value, and most keys kept at once.
pub const MAX_VALUE: usize = 64;
pub const MAX_KEYS: usize = 24;

/// Every key there is. A number is never used again for something else: an old record with it
/// would be read as the new thing. 0 and 0xFFFF are not keys.
pub mod key {
    /// "Look around" (the dashboard follows the head): one byte, 0 off, 1 on.
    pub const LOOK_AROUND: u16 = 1;
    /// "Hold to open" (resting on a menu item opens it): one byte, 0 off, 1 on.
    pub const HOLD_TO_OPEN: u16 = 2;
    /// The compass's own magnetism: the fitted centre (x, y, z) and radius, four `f32`,
    /// little-endian, microtesla. 16 bytes.
    pub const COMPASS_FIT: u16 = 3;
    /// How the compass lies in the head, from the guided set-up: the forward axis (three
    /// `f32`, little-endian) and one byte, 1 if mirrored. 13 bytes.
    pub const COMPASS_MAP: u16 = 4;
    /// (5 is "Motion", named in the firmware's `saved.rs`.)
    /// From the phone, for the compass: the declination here and the trim found by walking,
    /// two `i16`, little-endian, tenths of a degree; -32768 for a declination not known. 4 bytes.
    pub const COMPASS_NORTH: u16 = 6;
    /// "Factory depth" (the two eyes' pictures as the factory measured this pair): one byte,
    /// 0 off, 1 on.
    pub const FACTORY_DEPTH: u16 = 7;
    /// How the last run went, in 15 events of four bytes (`io_local_bt::black_box`): 64 bytes.
    /// Written once in each run and after trouble with the link: at most once a minute, 24 times a day.
    pub const LAST_RUN: u16 = 8;
    /// How far the crown is turned for one step: one byte, 0 Light, 1 Medium, 2 Firm.
    pub const CROWN_LEVEL: u16 = 9;
    /// "Extra memory" (its clock kept on): one byte, 0 off, 1 on, 2 on and being tried, until
    /// a minute after its check (a start that finds this switches it off), 3 switched off by such a start. `io_local_hal::psram_keep`.
    pub const EXTRA_MEMORY: u16 = 10;
    /// The dashboard that is home: two bytes, the slot (0 the built-in one, 1 to 8), and 0 in
    /// use, 1 in use and being tried (a start that finds this switches it off), 2 switched off
    /// because of trouble. `io_local_layout::link`.
    pub const DASHBOARD: u16 = 11;
    /// What the battery-powered chips held at a good moment (`io_local_sensors::held::Record`), in
    /// three parts of 64 bytes: this key and the two after it (12, 13, 14). Written on the first
    /// good run and when the owner asks, never otherwise.
    pub const HELD: u16 = 12;
    /// "Mark my own voice" (the bone-conduction pickup open beside the left microphone while
    /// listening, `io_local_hal::mic_wearer`): one byte, 0 off, 1 on.
    pub const WEARER: u16 = 15;
    /// There are coding agents to show, as the phone last said (`FIELD_HAS_AGENTS`): one byte, 0 no,
    /// 1 yes. Nothing saved is no.
    pub const AGENTS: u16 = 16;
    /// The alarms, as Lens set them (`io_local_app_sdk::alarms`, 25 bytes); no names.
    pub const ALARMS: u16 = 17;
    /// How they stand: from when each rings next, what is put off, what was missed (44 bytes).
    pub const ALARM_STATE: u16 = 18;
    /// The timers running: when each ends in UTC, and its number, the phone's end time (25 bytes).
    pub const TIMERS: u16 = 19;
    /// How far the power chip's calendar is from UTC, and the time zone (17 bytes).
    pub const CLOCK: u16 = 20;
    /// The moments the wearer marked and the phone does not have yet (`io_local_shell::mark`): at
    /// most 62 bytes. Written a few seconds after a mark is made or taken.
    pub const MARKS: u16 = 21;
    /// The rules for alerts and how long a look lasts: `io_local_protocol::alerts::AlertRules`, 9 bytes.
    pub const ALERTS: u16 = 22;
    /// "Eye fit" (each eye's picture up or down, and the two closer or apart): four bytes,
    /// `[1, left+8, right+8, closer+8]`. Used by the firmware's `saved.rs`.
    pub const EYES: u16 = 23;
}

const BLOCK_MAGIC: u32 = 0x5641_534F; // "OSAV"
const RECORD_MAGIC: u32 = 0x5256_534F; // "OSVR"
const VERSION: u16 = 1;
const BLOCK_HEAD: usize = 20;
const RECORD_HEAD: usize = 16;
/// The record that says a block's copy is whole. Its value is the block's sequence number.
const KEY_WHOLE: u16 = 0xFFFF;
const NONE: u8 = 0xFF;

/// The physical page for `page` of `block`, if the block is one of the four. Every erase and
/// program here goes through this (or [`in_reserve`]) first.
pub const fn reserve_page(block: u16, page: u32) -> Option<u32> {
    if in_reserve(block) && page < PAGES { Some(block as u32 * PAGES + page) } else { None }
}

pub const fn in_reserve(block: u16) -> bool {
    block >= RESERVE_FIRST && block <= RESERVE_LAST
}

/// Whether these bytes (the first 20 of a block's first page, or more) are this store's
/// header: the block is the store's, written by it at some time.
pub fn is_block_header(head: &[u8]) -> bool {
    head.len() >= BLOCK_HEAD && block_header_read(head).is_some()
}

/// Whether the store may write to its four blocks. They lie in what was stock's data area,
/// so they may be written only once that area has been taken from stock: either sound is
/// kept on the glasses now (`sound_kept`: the audio log's mark is on the chip), or the area was
/// taken in this start (`taken`), or it was at some time and a store wrote a block of its own then
/// (`store_block`: one of these four, or of the dashboards' four, carries its store's header).
/// Switching sound-keeping off later erases the sound and its mark, not the stores, so what was
/// saved before is still read and can still be changed. Sound need never have been kept.
/// On glasses whose area has never been taken none is true, and nothing is written.
pub const fn may_write(sound_kept: bool, taken: bool, store_block: bool) -> bool {
    sound_kept || taken || store_block
}

/// What the audio store knows of the four blocks, told at every call that may erase one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reserve {
    /// The block map has not replaced it (a replaced block is a bad one, and never touched).
    pub usable: [bool; RESERVE_BLOCKS],
    /// The audio log holds sound in it ([`audio_log::AudioLog::holds`]): not ours yet.
    pub held: [bool; RESERVE_BLOCKS],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// The block map has replaced it: never touched.
    Absent,
    /// Free: erased before it is used.
    Free,
    /// Carries this store's header.
    Ours,
    /// Carries the audio log's header: not ours until the audio log has erased it.
    Audio,
    /// An erase or a program failed here in this boot.
    Bad,
}

/// Why there is no store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Fewer than two of the four blocks can be used (`good` can).
    TooFewBlocks { good: u8 },
    /// Enough would do, but `held` of them still hold sound the phone has not taken.
    OldSound { held: u8 },
}

/// How the store stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub unavailable: Option<Why>,
    /// The block in use, if one has been written.
    pub block: Option<u16>,
    pub records: u8,
    pub used_pct: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveError {
    /// No store: see [`Status::unavailable`].
    Unavailable,
    /// No block would take the records.
    NoRoom,
    /// The value is too long, the key is not one, or there are already [`MAX_KEYS`] keys.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    /// Written and read back: where.
    Written { block: u16, page: u8 },
    /// The stored value is already this: nothing was written.
    Same,
    /// One step of the work was done and there is more: call again with the same value.
    More,
}

#[derive(Clone, Copy)]
struct Move {
    dest: u8,
    /// The next page of `dest` to write (0: its header), and the next key to copy.
    page: u8,
    at: u8,
    /// Where each key's record went in `dest` (0: it could not be read, and is dropped).
    moved: [u8; MAX_KEYS],
}

pub struct SavedLog {
    slot: [Slot; RESERVE_BLOCKS],
    sequence: [u32; RESERVE_BLOCKS],
    active: u8,
    /// The next blank page of the active block (64: full).
    next_page: u8,
    /// Programs that failed in the active block, one after another; after two it is given up.
    fails: u8,
    failing: bool,
    next_record: u32,
    keys: [u16; MAX_KEYS],
    pages: [u8; MAX_KEYS],
    count: u8,
    moving: Option<Move>,
    /// Pages programmed, blocks erased, and reads the chip had to correct, in this boot.
    pub programs: u32,
    pub erases: u32,
    pub corrected: u32,
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn half(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn checksum(bytes: &[u8]) -> u32 {
    crate::factory::crc32(bytes)
}

/// A block's header page. What follows the header is zeros, so the page never looks blank.
fn block_header(page: &mut [u8; PAGE], sequence: u32) {
    page.fill(0);
    page[0..4].copy_from_slice(&BLOCK_MAGIC.to_le_bytes());
    page[4..8].copy_from_slice(&(VERSION as u32).to_le_bytes());
    page[8..12].copy_from_slice(&sequence.to_le_bytes());
    page[12..16].copy_from_slice(&(!sequence).to_le_bytes());
    let sum = checksum(&page[..BLOCK_HEAD - 4]);
    page[BLOCK_HEAD - 4..BLOCK_HEAD].copy_from_slice(&sum.to_le_bytes());
}

fn block_header_read(head: &[u8]) -> Option<u32> {
    let good = word(head, 0) == BLOCK_MAGIC
        && word(head, 4) == VERSION as u32
        && word(head, 12) == !word(head, 8)
        && word(head, BLOCK_HEAD - 4) == checksum(&head[..BLOCK_HEAD - 4]);
    good.then(|| word(head, 8))
}

/// A record page: magic, version, key, sequence, length (twice, once inverted), the value, and
/// a checksum of all of it.
fn record(page: &mut [u8; PAGE], key: u16, sequence: u32, value: &[u8]) {
    page.fill(0);
    page[0..4].copy_from_slice(&RECORD_MAGIC.to_le_bytes());
    page[4..6].copy_from_slice(&VERSION.to_le_bytes());
    page[6..8].copy_from_slice(&key.to_le_bytes());
    page[8..12].copy_from_slice(&sequence.to_le_bytes());
    page[12..14].copy_from_slice(&(value.len() as u16).to_le_bytes());
    page[14..16].copy_from_slice(&(!(value.len() as u16)).to_le_bytes());
    let end = RECORD_HEAD + value.len();
    page[RECORD_HEAD..end].copy_from_slice(value);
    let sum = checksum(&page[..end]);
    page[end..end + 4].copy_from_slice(&sum.to_le_bytes());
}

/// What a page holds.
enum Page {
    Blank,
    /// Something that is not a whole record: torn by a power cut, damaged, or not ours.
    Spoiled,
    Record { key: u16, sequence: u32, len: usize, value: [u8; MAX_VALUE] },
}

impl SavedLog {
    pub const fn new() -> Self {
        Self {
            slot: [Slot::Free; RESERVE_BLOCKS],
            sequence: [0; RESERVE_BLOCKS],
            active: NONE,
            next_page: PAGES as u8,
            fails: 0,
            failing: false,
            next_record: 1,
            keys: [0; MAX_KEYS],
            pages: [0; MAX_KEYS],
            count: 0,
            moving: None,
            programs: 0,
            erases: 0,
            corrected: 0,
        }
    }

    fn block(at: u8) -> u16 {
        RESERVE_FIRST + at as u16
    }

    fn read<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8, page: u8, col: usize, out: &mut [u8]) -> bool {
        match chip.read(Self::block(at) as u32 * PAGES + page as u32, col as u16, out) {
            Ok(corrected) => {
                self.corrected += corrected as u32;
                true
            }
            Err(_) => false,
        }
    }

    fn read_page<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8, page: u8) -> Page {
        let mut head = [0u8; RECORD_HEAD];
        if !self.read(chip, at, page, 0, &mut head) {
            return Page::Spoiled;
        }
        if head.iter().all(|&byte| byte == 0xFF) {
            // A written page ends in zeros: one whose start was lost and whose end was not is not blank.
            let mut tail = [0u8; 8];
            let blank = self.read(chip, at, page, PAGE - tail.len(), &mut tail) && tail.iter().all(|&byte| byte == 0xFF);
            return if blank { Page::Blank } else { Page::Spoiled };
        }
        let len = half(&head, 12) as usize;
        if word(&head, 0) != RECORD_MAGIC || half(&head, 4) != VERSION || len > MAX_VALUE || half(&head, 14) != !(len as u16) {
            return Page::Spoiled;
        }
        let mut whole = [0u8; RECORD_HEAD + MAX_VALUE + 4];
        whole[..RECORD_HEAD].copy_from_slice(&head);
        let end = RECORD_HEAD + len;
        if !self.read(chip, at, page, RECORD_HEAD, &mut whole[RECORD_HEAD..end + 4]) || word(&whole, end) != checksum(&whole[..end]) {
            return Page::Spoiled;
        }
        let mut value = [0u8; MAX_VALUE];
        value[..len].copy_from_slice(&whole[RECORD_HEAD..end]);
        Page::Record { key: half(&head, 6), sequence: word(&head, 8), len, value }
    }

    /// What kind of block this is, from its first page.
    fn look<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8) -> (Slot, u32) {
        let mut head = [0u8; audio_log::HEADER];
        if !self.read(chip, at, 0, 0, &mut head) {
            return (Slot::Free, 0);
        }
        if audio_log::is_header(&head) {
            (Slot::Audio, 0)
        } else if let Some(sequence) = block_header_read(&head) {
            (Slot::Ours, sequence)
        } else {
            (Slot::Free, 0)
        }
    }

    fn index_of(&self, key: u16) -> Option<usize> {
        self.keys[..self.count as usize].iter().position(|&have| have == key)
    }

    fn index_put(&mut self, key: u16, page: u8) {
        if let Some(at) = self.index_of(key) {
            self.pages[at] = page;
        } else if (self.count as usize) < MAX_KEYS {
            self.keys[self.count as usize] = key;
            self.pages[self.count as usize] = page;
            self.count += 1;
        }
    }

    /// Reads one block's records into the index. `None`: the block is not whole (its copy was
    /// cut short). Otherwise its first blank page.
    fn read_block<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8) -> Option<u8> {
        self.count = 0;
        let mut whole = false;
        let mut page = 1u8;
        while (page as u32) < PAGES {
            match self.read_page(chip, at, page) {
                Page::Blank => break,
                Page::Spoiled => {}
                Page::Record { key, sequence, len, value } => {
                    self.next_record = self.next_record.max(sequence.saturating_add(1));
                    if key == KEY_WHOLE {
                        whole |= len == 4 && word(&value, 0) == self.sequence[at as usize];
                    } else if key != 0 {
                        self.index_put(key, page);
                    }
                }
            }
            page += 1;
        }
        whole.then_some(page)
    }

    /// Finds the store. Reads only.
    pub fn mount<C: AudioChip + ?Sized>(&mut self, chip: &mut C, reserve: Reserve) -> Status {
        self.active = NONE;
        self.next_page = PAGES as u8;
        self.count = 0;
        self.moving = None;
        self.fails = 0;
        self.failing = false;
        for at in 0..RESERVE_BLOCKS {
            if !reserve.usable[at] {
                self.slot[at] = Slot::Absent;
            } else if reserve.held[at] {
                self.slot[at] = Slot::Audio;
            } else if self.slot[at] != Slot::Bad {
                (self.slot[at], self.sequence[at]) = self.look(chip, at as u8);
            }
        }
        // The newest block that is whole. One that is not was a copy cut short: free again.
        loop {
            let newest = (0..RESERVE_BLOCKS).filter(|&at| self.slot[at] == Slot::Ours).max_by_key(|&at| self.sequence[at]);
            let Some(at) = newest else { break };
            if let Some(next_page) = self.read_block(chip, at as u8) {
                self.active = at as u8;
                self.next_page = next_page;
                break;
            }
            self.slot[at] = Slot::Free;
            self.count = 0;
        }
        self.status()
    }

    pub fn status(&self) -> Status {
        let count = |want: fn(Slot) -> bool| self.slot.iter().filter(|&&slot| want(slot)).count() as u8;
        let good = count(|slot| matches!(slot, Slot::Free | Slot::Ours));
        let held = count(|slot| slot == Slot::Audio);
        let unavailable = if good >= 2 {
            None
        } else if good + held >= 2 {
            Some(Why::OldSound { held })
        } else {
            Some(Why::TooFewBlocks { good })
        };
        let written = self.active != NONE;
        Status {
            unavailable,
            block: written.then(|| Self::block(self.active)),
            records: self.count,
            used_pct: if written { (self.next_page as u32 * 100 / PAGES) as u8 } else { 0 },
        }
    }

    pub fn available(&self) -> bool {
        self.status().unavailable.is_none()
    }

    /// The stored value of `key`, into `out`: how long it is. `None`: there is none (or no
    /// store, or `out` is too short): the caller's default stands.
    pub fn get<C: AudioChip + ?Sized>(&mut self, chip: &mut C, key: u16, out: &mut [u8]) -> Option<usize> {
        if !self.available() || self.active == NONE {
            return None;
        }
        let page = self.pages[self.index_of(key)?];
        match self.read_page(chip, self.active, page) {
            Page::Record { key: found, len, value, .. } if found == key && len <= out.len() => {
                out[..len].copy_from_slice(&value[..len]);
                Some(len)
            }
            _ => None,
        }
    }

    fn erase<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8) -> bool {
        let block = Self::block(at);
        if !in_reserve(block) {
            return false;
        }
        self.erases += 1;
        chip.erase(block).is_ok()
    }

    /// Programs a page and reads it back whole. Anything but the same bytes is a failure.
    fn program<C: AudioChip + ?Sized>(&mut self, chip: &mut C, at: u8, page: u8, data: &[u8; PAGE]) -> bool {
        let Some(physical) = reserve_page(Self::block(at), page as u32) else { return false };
        self.programs += 1;
        if chip.program(physical, data).is_err() {
            return false;
        }
        let mut back = [0u8; 64];
        for from in (0..PAGE).step_by(back.len()) {
            if !self.read(chip, at, page, from, &mut back) || back != data[from..from + back.len()] {
                return false;
            }
        }
        true
    }

    /// Stores `value` for `key`, unless it is what is stored already. Does at most one erase or
    /// one page program; [`Put::More`] means call again. `scratch` is a page to build in.
    pub fn put<C: AudioChip + ?Sized>(
        &mut self,
        chip: &mut C,
        reserve: Reserve,
        scratch: &mut [u8; PAGE],
        key: u16,
        value: &[u8],
    ) -> Result<Put, SaveError> {
        if key == 0 || key == KEY_WHOLE || value.len() > MAX_VALUE {
            return Err(SaveError::Refused);
        }
        if !self.available() {
            return Err(SaveError::Unavailable);
        }
        let mut stored = [0u8; MAX_VALUE];
        if self.get(chip, key, &mut stored).is_some_and(|len| &stored[..len] == value) {
            return Ok(Put::Same);
        }
        if self.index_of(key).is_none() && self.count as usize >= MAX_KEYS {
            return Err(SaveError::Refused);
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
        record(scratch, key, self.next_record, value);
        if self.program(chip, self.active, page, scratch) {
            self.next_record += 1;
            self.fails = 0;
            self.index_put(key, page);
            return Ok(Put::Written { block: Self::block(self.active), page });
        }
        // The page is left behind. Twice running: the block is given up for the next one.
        self.fails += 1;
        if self.fails >= 2 {
            self.failing = true;
            self.next_page = PAGES as u8;
        }
        Ok(Put::More)
    }

    /// Picks the next block to copy into and erases it. One erase at most.
    fn move_begin<C: AudioChip + ?Sized>(&mut self, chip: &mut C, reserve: Reserve) -> Result<(), SaveError> {
        let from = if self.active == NONE { RESERVE_BLOCKS - 1 } else { self.active as usize };
        for step in 1..=RESERVE_BLOCKS {
            let at = (from + step) % RESERVE_BLOCKS;
            if at as u8 == self.active || matches!(self.slot[at], Slot::Absent | Slot::Bad) {
                continue;
            }
            // Looked at again now, whatever it was before: a block with sound in it is the
            // audio log's until that has erased it.
            if reserve.held[at] || self.look(chip, at as u8).0 == Slot::Audio {
                self.slot[at] = Slot::Audio;
                continue;
            }
            if !self.erase(chip, at as u8) {
                self.slot[at] = Slot::Bad;
                return Ok(());
            }
            self.slot[at] = Slot::Free;
            self.moving = Some(Move { dest: at as u8, page: 0, at: 0, moved: [0; MAX_KEYS] });
            return Ok(());
        }
        Err(if self.available() { SaveError::NoRoom } else { SaveError::Unavailable })
    }

    /// One page of the copy: the header, a record, or the last record that makes it count.
    fn move_step<C: AudioChip + ?Sized>(&mut self, chip: &mut C, scratch: &mut [u8; PAGE]) {
        let Some(mut moving) = self.moving.take() else { return };
        let dest = moving.dest;
        let sequence = if self.active == NONE { 1 } else { self.sequence[self.active as usize].saturating_add(1) };
        let written = if moving.page == 0 {
            block_header(scratch, sequence);
            self.program(chip, dest, 0, scratch)
        } else if moving.at < self.count {
            let at = moving.at as usize;
            moving.at += 1;
            match self.read_page(chip, self.active, self.pages[at]) {
                Page::Record { key, len, value, .. } if key == self.keys[at] => {
                    record(scratch, key, self.next_record, &value[..len]);
                    self.next_record += 1;
                    moving.moved[at] = moving.page;
                    self.program(chip, dest, moving.page, scratch)
                }
                // It no longer reads: there is nothing to copy, and no page is used.
                _ => {
                    self.moving = Some(moving);
                    return;
                }
            }
        } else {
            record(scratch, KEY_WHOLE, self.next_record, &sequence.to_le_bytes());
            self.next_record += 1;
            if !self.program(chip, dest, moving.page, scratch) {
                self.slot[dest as usize] = Slot::Bad;
                return;
            }
            // The new block counts from here. The old one is not written to: it is older.
            if self.active != NONE && self.failing {
                self.slot[self.active as usize] = Slot::Bad;
            }
            let mut kept = 0;
            for at in 0..self.count as usize {
                if moving.moved[at] != 0 {
                    self.keys[kept] = self.keys[at];
                    self.pages[kept] = moving.moved[at];
                    kept += 1;
                }
            }
            self.count = kept as u8;
            self.slot[dest as usize] = Slot::Ours;
            self.sequence[dest as usize] = sequence;
            self.active = dest;
            self.next_page = moving.page + 1;
            self.fails = 0;
            self.failing = false;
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

#[cfg(test)]
pub(crate) mod tests;
