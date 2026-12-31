//! The glasses' side of keeping sound while the phone is away: the log in
//! `io_local_storage::audio_log`, joined to the real NAND chip, and the one-block test that must
//! pass on a pair of glasses before anything else is written to them.
//!
//! This file and `io_local_storage::nand::audio_*` are the only code in io-local that changes the
//! NAND chip. What they can send it: write enable (`0x06`), block erase (`0xD8`), program load
//! (`0x02`, `0x84`), program execute (`0x10`), and the reads the backup uses (`0x13`, `0x0B`,
//! `0x0F`), and one set-feature, once a start, that takes the chip's block lock off as stock
//! does (`nand::clear_protection`). If the lock stays on nothing is written and the test says
//! so, but what is stored can still be read. Only blocks 465..=1003 (stock's data partition) can
//! be reached, and of those only the ones the block map has not replaced.
//!
//! Nothing is kept on the chip until two things have happened: the one-block test has passed
//! since the glasses were last switched on, and the phone has said to keep sound here, or to take
//! the area for dashboards and settings alone (kind 27, `set` and `take`). That second step is the one that cannot be undone: it erases the two
//! blocks stock's filesystem starts from, so stock finds no filesystem and makes itself a new,
//! empty one if it ever runs again (proved from stock's code: see the store's notes). It is
//! logged. For sound it leaves the log's mark on the chip, which is what "kept" means from then on:
//! there is no other flag. Switching it off erases the log and the mark.
//!
//! Nothing here is called from an interrupt, and nothing waits with interrupts off: every
//! critical section is one command or at most 64 bytes on the wire (about 0.2 ms).
//!
//! For the microphone task: see `scratchpad/audiostore/API.md`.

// The calls for the microphone task are not used until it spills to the store.
#![allow(dead_code)]

use core::cell::UnsafeCell;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use io_local_pac::{mem, read32, write32};
use io_local_storage::audio_ack;
use io_local_storage::audio_log::{self, AudioChip, AudioLog, BlockTest, ChipFault, LogError, PageCache, TestPhase, MAX_BLOCKS, PAGE};
use io_local_storage::nand::{self, EccClass};
use io_local_storage::saved_log::{DASH_FIRST, Reserve, RESERVE_BLOCKS, RESERVE_FIRST};
use io_local_storage::NandFlash;

pub const KIND_TEST: u32 = 24;
pub const KIND_STATUS: u32 = 25;
pub const KIND_FORGET: u32 = 26;
/// Whether sound is kept on the chip: asked, switched on (the takeover), or switched off.
pub const KIND_KEEP: u32 = 27;
/// The phone reads stored sound, says what it has, and says what its clock reads.
pub const KIND_READ: u32 = 28;

/// Where stock's data partition starts, how many blocks it has, and where its table of
/// physical blocks is in a record of the block map.
const DATA_FIRST: u16 = 465;
const DATA_BLOCKS: usize = 539;
const DATA_TABLE: usize = 0x4C8;
/// Stock's filesystem keeps its root in the partition's first two blocks. The log never writes
/// them; it erases them, so that stock finds no filesystem (and makes a new one) rather than
/// one whose files have been written over.
const KEPT_BLANK: usize = 2;
/// Nothing is written until the boot latch has been re-armed.
const QUIET_AFTER_BOOT_MS: u64 = 75_000;

/// The note that survives a warm reset: a magic word, where the test got to, and the block.
const NOTE: u32 = mem::BOOT_RECORD_ADDR + 0x1800;
const NOTE_MAGIC: u32 = 0x4F53_5454; // "OSTT"
const NOTE_RUNNING: u32 = 1;
const NOTE_PASSED: u32 = 2;
const NOTE_FAILED: u32 = 3;
/// A test was running when the glasses restarted. It is not run again without being told to.
const NOTE_CUT_SHORT: u32 = 4;

fn note() -> (u32, u32) {
    // SAFETY: three words of retained RAM that nothing else uses (see the API note).
    unsafe {
        if read32(NOTE) == NOTE_MAGIC { (read32(NOTE + 4), read32(NOTE + 8)) } else { (0, 0) }
    }
}

fn set_note(state: u32, block: u32) {
    // SAFETY: as above.
    unsafe {
        write32(NOTE, NOTE_MAGIC);
        write32(NOTE + 4, state);
        write32(NOTE + 8, block);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Not allowed to write now: not tested, too soon after boot, an update is running, or the chip is locked.
    Off,
    /// Called while another call was in progress.
    Busy,
    NoRoom,
    Missing,
    Damaged,
}

impl From<LogError> for Error {
    fn from(error: LogError) -> Self {
        match error {
            LogError::NoRoom => Self::NoRoom,
            LogError::Missing => Self::Missing,
            LogError::Damaged => Self::Damaged,
        }
    }
}

static NAND: NandFlash = NandFlash::new();

struct Chip;

impl Chip {
    /// Waits for an erase or program with interrupts on, and gives the chip's status.
    fn wait(limit_ms: u64) -> Result<u8, ChipFault> {
        let began = io_local_hal::time::now_ms();
        loop {
            match nand::audio_busy() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {}
                Err(_) => return Err(ChipFault::Failed),
            }
            if io_local_hal::time::now_ms().wrapping_sub(began) > limit_ms {
                return Err(ChipFault::Failed);
            }
        }
    }

    /// `bit`: the chip's failure bit for what was just done. A locked block fails the same
    /// way as a worn one, so the first failure of a start looks at the lock again (reads it
    /// only: it is taken off at the start and at no other time). If it is back, writing stops.
    /// `fault`: what it was, for [`FAULT`].
    fn outcome(status: Result<u8, ChipFault>, bit: u8, fault: u32) -> Result<(), ChipFault> {
        if status.is_ok_and(|status| status & bit == 0) {
            return Ok(());
        }
        FAULT.store(fault, Ordering::Relaxed);
        let (what, page) = (if fault & FAULT_PROGRAM != 0 { "program" } else { "erase" }, fault & !FAULT_PROGRAM);
        // 0xFF: it did not end in time.
        crate::log_println!("[NAND] {} failed: block {} page {}, status 0x{:02x}", what, page / 64, page % 64, status.unwrap_or(0xFF));
        if !RECHECKED.swap(true, Ordering::Relaxed)
            && let Ok(now) = NAND.get_feature(nand::FEATURE_PROTECT)
        {
            crate::log_println!("[NAND] a write failed; protection is 0x{:02x}", now);
            if now & nand::PROTECT_BLOCKS != 0 {
                UNLOCKED.store(false, Ordering::Relaxed);
            }
        }
        Err(ChipFault::Failed)
    }
}

impl AudioChip for Chip {
    fn erase(&mut self, block: u16) -> Result<(), ChipFault> { #[cfg(feature = "new-switcher")] if (block as u32) < package_end() { return Err(ChipFault::Failed); }
        if !UNLOCKED.load(Ordering::Relaxed) {
            return Err(ChipFault::Failed);
        }
        nand::audio_erase_begin(block as u32).map_err(|_| ChipFault::Failed)?;
        Self::outcome(Self::wait(50), nand::AUDIO_ERASE_FAILED, block as u32 * 64)
    }

    fn program(&mut self, page: u32, data: &[u8; PAGE]) -> Result<(), ChipFault> { #[cfg(feature = "new-switcher")] if page / 64 < package_end() { return Err(ChipFault::Failed); }
        if !UNLOCKED.load(Ordering::Relaxed) {
            return Err(ChipFault::Failed);
        }
        for (index, piece) in data.chunks(nand::AUDIO_PIECE).enumerate() {
            nand::audio_program_load((index * nand::AUDIO_PIECE) as u16, piece, index == 0).map_err(|_| ChipFault::Failed)?;
        }
        nand::audio_program_begin(page).map_err(|_| ChipFault::Failed)?;
        Self::outcome(Self::wait(20), nand::AUDIO_PROGRAM_FAILED, FAULT_PROGRAM | page)
    }

    fn read(&mut self, page: u32, col: u16, out: &mut [u8]) -> Result<bool, ChipFault> {
        // The page goes into the chip's buffer in a stretch of its own, so that no stretch with
        // interrupts off has both that wait and bytes to move.
        NAND.read_page_slice_status(page, 0, &mut []).map_err(|_| ChipFault::Uncorrectable)?;
        let mut worst = EccClass::Clean;
        for (index, piece) in out.chunks_mut(nand::AUDIO_PIECE).enumerate() {
            let status = NAND
                .read_page_slice_status(page, col + (index * nand::AUDIO_PIECE) as u16, piece)
                .map_err(|_| ChipFault::Uncorrectable)?;
            worst = worst.worse(EccClass::from_status(status));
        }
        match worst {
            EccClass::Failed => Err(ChipFault::Uncorrectable),
            EccClass::Clean => Ok(false),
            _ => Ok(true),
        }
    }
}

struct State {
    /// The log and the test are held in place (the log is 9 KB): `has_log` and `has_test` say
    /// whether they have been set up. Everything here starts as zeros, so none of it is carried
    /// in the firmware's image.
    log: AudioLog,
    has_log: bool,
    test: BlockTest,
    has_test: bool,
    /// Stock's two root blocks have been seen (or made) blank in this boot.
    taken: bool,
    /// The headers of an earlier boot were found: the storage was tested and taken before.
    found: bool,
    /// The page the phone is reading.
    cache: PageCache,
    /// The microphone block on its way from the ring in memory to the chip.
    spill: [u8; PAGE],
    /// Which of the four blocks set aside for saved settings, and of the four before them set
    /// aside for dashboards, the block map has not replaced.
    reserve: [bool; RESERVE_BLOCKS],
    dash_reserve: [bool; RESERVE_BLOCKS],
}

struct Shared(UnsafeCell<State>);
impl State {
    fn log(&self) -> Option<&AudioLog> {
        self.has_log.then_some(&self.log)
    }

    fn log_mut(&mut self) -> Option<&mut AudioLog> {
        if self.has_log { Some(&mut self.log) } else { None }
    }

    fn test(&self) -> Option<&BlockTest> {
        self.has_test.then_some(&self.test)
    }
}

// SAFETY: only ever entered through `with`, which lets one caller in at a time.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State { log: AudioLog::empty(), has_log: false, test: BlockTest::idle(), has_test: false, taken: false, found: false, cache: PageCache::new(), spill: [0; PAGE], reserve: [false; RESERVE_BLOCKS], dash_reserve: [false; RESERVE_BLOCKS] }));
static BUSY: AtomicBool = AtomicBool::new(false);
static PASSED: AtomicBool = AtomicBool::new(false);
/// 0 not looked at, 1 can be read, 2 not usable (no chip, no block map, or no error correction).
static CHIP: AtomicU8 = AtomicU8::new(0);
/// The chip's block lock is off: it can be written as well as read. Set by `look`.
static UNLOCKED: AtomicBool = AtomicBool::new(false);
/// The lock has been looked at again after a failed write (once a start).
static RECHECKED: AtomicBool = AtomicBool::new(false);
/// How far `look` got when the chip was found not usable.
static WHY_NOT: AtomicU8 = AtomicU8::new(0);

/// The last erase or program that failed since the start: the page, and [`FAULT_PROGRAM`]. 0: none.
static FAULT: AtomicU32 = AtomicU32::new(0);
const FAULT_PROGRAM: u32 = 1 << 31;

/// The end of an answer: the chip's name, and [`FAULT`], as in `,"id":"C881C8","fault":2147547840}`.
fn write_end(json: &mut heapless::String<192>) -> core::fmt::Result {
    write!(json, ",\"id\":\"{:06X}\",\"fault\":{}}}", crate::store_backup::nand_id(), FAULT.load(Ordering::Relaxed))
}

fn why_not_usable() -> &'static str {
    match WHY_NOT.load(Ordering::Relaxed) {
        1 if crate::store_backup::nand_id() != 0 => "the storage chip is of a kind io-local does not know",
        3 => "the storage chip has its error correction off",
        4 => "the storage chip's block map could not be read",
        5 => "the storage chip's block map leaves too few blocks",
        _ => "the storage chip did not answer",
    }
}

/// Whether the chip is being used right now: asked from the microphone's reader, an interrupt.
#[inline]
pub fn in_use() -> bool {
    BUSY.load(Ordering::Relaxed)
}

fn with<R>(work: impl FnOnce(&mut State) -> R) -> Result<R, Error> {
    if BUSY.swap(true, Ordering::Acquire) {
        return Err(Error::Busy);
    }
    // SAFETY: BUSY admits one caller, and nothing here is reached from an interrupt.
    let result = work(unsafe { &mut *STATE.0.get() });
    BUSY.store(false, Ordering::Release);
    Ok(result)
}

/// The blocks the log may use: stock's data partition, less its first two and less any block
/// the block map has replaced with a spare (a bad one). `None` if the map cannot be read.
fn ring() -> Option<([u16; MAX_BLOCKS], usize)> {
    let mut best: Option<(u32, u32)> = None;
    for slot in 0..32u32 {
        let mut head = [0u8; 12];
        NAND.read_page_slice_status(slot * 2, 0, &mut head).ok()?;
        let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        if word(0) == 0x4E41_4E44 && word(4) == 2 && word(8) != u32::MAX && best.is_none_or(|(_, seq)| word(8) > seq) {
            best = Some((slot, word(8)));
        }
    }
    let (slot, _) = best?;
    let mut blocks = [0u16; MAX_BLOCKS];
    let mut count = 0;
    for index in KEPT_BLANK..DATA_BLOCKS { #[cfg(feature = "new-switcher")] if DATA_FIRST as u32 + (index as u32) < package_end() { continue; }
        // The table crosses from the record's first page into its second.
        let at = DATA_TABLE + index * 2;
        let mut entry = [0u8; 2];
        NAND.read_page_slice_status(slot * 2 + (at / PAGE) as u32, (at % PAGE) as u16, &mut entry).ok()?;
        if u16::from_le_bytes(entry) == DATA_FIRST + index as u16 {
            blocks[count] = DATA_FIRST + index as u16;
            count += 1;
        }
    }
    WHY_NOT.store(5, Ordering::Relaxed);
    (count >= 16).then_some((blocks, count))
}

/// Looks at the chip once: is it there and correcting errors, and is there a log on it. Takes
/// its block lock off first; if that fails the chip can still be read (see [`refused`]).
fn look(state: &mut State) -> bool {
    match CHIP.load(Ordering::Relaxed) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    let usable = (|| {
        WHY_NOT.store(1, Ordering::Relaxed);
        if !crate::store_backup::nand_ready() {
            return None;
        }
        // The chip comes out of power-on with every block locked (seen on the glasses after a
        // full power reset); a warm restart keeps it as it was. It has been reset and has
        // given its name by now (`nand_ready`), so it is ready for this.
        match nand::clear_protection() {
            Ok(lock) => {
                crate::log_println!("[NAND] protection was 0x{:02x} now 0x{:02x}", lock.was, lock.now);
                UNLOCKED.store(!lock.locked(), Ordering::Relaxed);
            }
            Err(_) => crate::log_println!("[NAND] protection could not be read or cleared"),
        }
        // Error correction (B0 bit 4) must be on. It is not changed here.
        WHY_NOT.store(3, Ordering::Relaxed);
        if NAND.get_feature(0xB0).ok()? & 0x10 == 0 {
            return None;
        }
        WHY_NOT.store(4, Ordering::Relaxed);
        let (blocks, count) = ring()?;
        state.log.reset(&blocks[..count]);
        // The last four blocks are the saved settings' (`crate::saved`) and the four before them
        // the dashboards' (`crate::dash`): the log writes none of them from here on, and only
        // finishes with sound an earlier firmware left there.
        state.log.retire_from(DASH_FIRST);
        for (at, usable) in state.dash_reserve.iter_mut().enumerate() {
            *usable = blocks[..count].contains(&(DASH_FIRST + at as u16));
        }
        for (at, usable) in state.reserve.iter_mut().enumerate() {
            *usable = blocks[..count].contains(&(RESERVE_FIRST + at as u16));
        }
        let good = |of: &[bool]| of.iter().filter(|&&usable| usable).count();
        crate::log_println!(
            "[STORE] chip {:06X}: {} of 537 blocks in the block map, for dashboards {} of 4, for settings {} of 4",
            crate::store_backup::nand_id(), count, good(&state.dash_reserve), good(&state.reserve)
        );
        state.found = state.log.scan(&mut Chip);
        state.has_log = true;
        Some(())
    })()
    .is_some();
    if !usable {
        crate::log_println!("[STORE] chip {:06X} not used: {}", crate::store_backup::nand_id(), why_not_usable());
    }
    CHIP.store(if usable { 1 } else { 2 }, Ordering::Relaxed);
    usable
}

fn quiet() -> Option<&'static str> {
    if io_local_hal::time::now_ms() < QUIET_AFTER_BOOT_MS {
        Some("too soon after starting")
    } else if io_local_bt::bulk::paused() {
        Some("an update is running")
    } else {
        None
    }
}

const LOCKED: &str = "the storage chip is locked against writing";

/// Why nothing may be written now, if so. Reading needs only `look`.
fn refused(state: &mut State) -> Option<&'static str> {
    if let Some(why) = quiet() {
        Some(why)
    } else if !look(state) {
        Some(why_not_usable())
    } else if !UNLOCKED.load(Ordering::Relaxed) {
        Some(LOCKED)
    } else {
        None
    }
}

/// The one-block test has passed since the glasses were last switched on.
fn tested(state: &State) -> bool {
    let _ = state;
    PASSED.load(Ordering::Relaxed) || note().0 == NOTE_PASSED
}

/// The phone has said to keep sound here, now or before: the chip carries the log's mark.
fn kept(state: &State) -> bool {
    state.log().is_some_and(|log| log.kept())
}

/// Whether sound may be stored now.
pub fn ready() -> bool {
    with(|state| refused(state).is_none() && kept(state)).unwrap_or(false)
}

/// Makes sure stock's two root blocks are blank, once a boot, before the first write. The
/// first time ever this is the takeover (see `keep`); later it only finds them blank, unless
/// stock has run in between and made itself a new filesystem, which is then taken again: the
/// log is about to write over that filesystem's blocks, and stock must not find a root that
/// points into them.
fn take(state: &mut State, first: bool) -> Result<(), Error> { #[cfg(feature = "new-switcher")] if package_end() != 0 { return Ok(()); }
    if state.taken {
        return Ok(());
    }
    for block in DATA_FIRST..DATA_FIRST + KEPT_BLANK as u16 {
        let mut start = [0u8; 32];
        let read = Chip.read(block as u32 * 64, 0, &mut start);
        if read.is_err() || start.iter().any(|&byte| byte != 0xFF) {
            if first {
                crate::log_println!("[STORE] taking over stock's data area: erasing block {} (stock's filesystem root)", block);
            } else {
                crate::log_println!("[STORE] stock has run and made a filesystem since: erasing block {} again", block);
            }
            if Chip.erase(block).is_err() {
                crate::log_println!("[STORE] block {} (stock's filesystem root) would not erase: nothing is kept on the chip", block);
                return Err(Error::NoRoom);
            }
        }
    }
    state.taken = true;
    Ok(())
}

fn writing<R>(work: impl FnOnce(&mut AudioLog) -> Result<R, LogError>) -> Result<R, Error> {
    with(|state| {
        if refused(state).is_some() || !kept(state) {
            return Err(Error::Off);
        }
        take(state, false)?;
        state.cache.clear();
        let log = state.log_mut().ok_or(Error::Off)?;
        log.set_uptime(io_local_hal::time::now_ms());
        work(log).map_err(Error::from)
    })?
}

/// The phone's switch. On: the takeover, once, if the test has passed. Off: everything stored
/// and the mark are erased, a block a call. `Ok(true)`: it is now as asked.
fn keep(state: &mut State, on: bool) -> Result<bool, &'static str> {
    if let Some(why) = refused(state) {
        return Err(why);
    }
    if on {
        if kept(state) {
            return Ok(true);
        }
        take_first(state)?;
        let log = state.log_mut().ok_or("no log")?;
        log.set_uptime(io_local_hal::time::now_ms());
        log.mark(&mut Chip).map_err(|_| "no block would take the log's mark")?;
        crate::log_println!("[STORE] taken: {} blocks for sound; stock will make itself an empty data area if it runs", log.counts().blocks);
        Ok(true)
    } else {
        state.cache.clear();
        let Some(log) = state.log_mut() else { return Ok(true) };
        if !log.kept() {
            return Ok(true);
        }
        let done = log.unmark(&mut Chip);
        if done {
            crate::log_println!("[STORE] the phone says not to keep sound on the glasses: everything stored is erased");
        }
        Ok(done)
    }
}

/// The takeover, if it has not been made: only once the test has passed. The wearer has agreed to it.
fn take_first(state: &mut State) -> Result<(), &'static str> {
    if !tested(state) {
        return Err(NOT_TESTED);
    }
    crate::log_println!("[STORE] the phone says to use stock's data area (blocks 465 to 1003), once");
    take(state, true).map_err(|_| ROOT_STAYS)?;
    crate::extra_memory::storage_ready();
    Ok(())
}

/// The phone's word to take the area for dashboards and settings, with or without sound.
fn take_area(state: &mut State) -> Result<(), &'static str> {
    match refused(state) {
        Some(why) => Err(why),
        None if ours(state) => Ok(()),
        None => take_first(state),
    }
}

const NOT_TESTED: &str = "the storage test has not passed since the glasses were switched on";
const ROOT_STAYS: &str = "a block of stock's filesystem root would not erase";

/// Whether the area has been taken from stock (`saved_log::may_write`). At most eight short reads, made
/// only while no sound is kept and nothing was taken in this start.
fn ours(state: &State) -> bool {
    io_local_storage::saved_log::may_write(kept(state), state.taken, false) || io_local_storage::saved_log::may_write(false, false, store_block(state))
}

/// Whether one of the eight blocks set aside for dashboards and saved settings carries its
/// store's header.
fn store_block(state: &State) -> bool {
    state.dash_reserve.iter().chain(&state.reserve).zip(DASH_FIRST as u32..).any(|(&usable, block)| {
        let mut head = [0u8; 20];
        usable
            && Chip.read(block * 64, 0, &mut head).is_ok()
            && if block < RESERVE_FIRST as u32 { io_local_storage::dash_log::is_block_header(&head) } else { io_local_storage::saved_log::is_block_header(&head) }
    })
}

/// For the saved settings (`crate::saved`), which live in the last four blocks of this area:
/// the chip, what is known of those four, and a page to build in (the one the microphone's
/// blocks pass through, free between two of them). One caller at a time, the same as
/// everything here. Reading needs only a chip that answers, locked or not. Writing needs a chip
/// that can be written, not too soon after starting, no update running, and the area taken from
/// stock ([`ours`]). It does not need sound to be kept. Switching sound-keeping
/// off afterwards does not stop settings being saved. Until the first time, the area is still
/// stock's filesystem and nothing is written.
pub(crate) fn saved_access<R>(writing: bool, work: impl FnOnce(&mut dyn AudioChip, Reserve, &mut [u8; PAGE]) -> R) -> Result<R, &'static str> {
    access(RESERVE_FIRST, writing, work)
}

/// The same for the dashboards made in Lens (`crate::dash`), in the four blocks before those.
pub(crate) fn dash_access<R>(writing: bool, work: impl FnOnce(&mut dyn AudioChip, Reserve, &mut [u8; PAGE]) -> R) -> Result<R, &'static str> {
    access(DASH_FIRST, writing, work)
}

/// Another has the chip: it is free again in a moment.
pub(crate) const IN_USE: &str = "the storage chip is in use";

fn access<R>(first: u16, writing: bool, work: impl FnOnce(&mut dyn AudioChip, Reserve, &mut [u8; PAGE]) -> R) -> Result<R, &'static str> {
    with(|state| {
        if !look(state) {
            return Err(why_not_usable());
        }
        if writing {
            if let Some(why) = refused(state) {
                return Err(why);
            }
            if !ours(state) {
                return Err("the storage is still stock's: the phone has not said to take it");
            }
            take(state, false).map_err(|_| ROOT_STAYS)?;
        }
        let mut held = [false; RESERVE_BLOCKS];
        for (at, held) in held.iter_mut().enumerate() {
            *held = state.log.holds(first + at as u16);
        }
        let usable = if first == DASH_FIRST { state.dash_reserve } else { state.reserve };
        Ok(work(&mut Chip, Reserve { usable, held }, &mut state.spill))
    })
    .unwrap_or(Err(IN_USE))
}

/// Whether the phone has said to keep sound on the glasses (and they can).
pub fn keeping() -> bool {
    with(|state| look(state) && keeps(state)).unwrap_or(false)
}

/// As [`kept`], and the chip can be written: what the phone is told, so that it goes on asking
/// (and is told why not) while the chip is locked.
fn keeps(state: &State) -> bool {
    UNLOCKED.load(Ordering::Relaxed) && kept(state)
}

/// How long the phone must not have read before the microphone's blocks go to the chip.
pub const SPILL_AFTER_MS: u32 = 5_000;

/// For the listening task, a call a pass while the phone is not reading: moves the oldest
/// block the phone has not had from the ring in memory to the chip. `oldest` copies that block
/// into the buffer it is given and says its number (`None`: there is none); `stored` is told
/// the number once the block is on the chip and has read back right, and only then, so the
/// ring lets go of nothing that is not safely kept. Does nothing unless the phone has switched
/// keeping on. Takes about 15 ms with interrupts on, and 30 ms more when a new block of the
/// chip has to be erased for it (every 63 pages).
pub fn spill(oldest: impl FnOnce(&mut [u8; PAGE]) -> Option<u32>, stored: impl FnOnce(u32)) -> bool {
    with(|state| {
        if refused(state).is_some() || !kept(state) {
            return false;
        }
        let Some(number) = oldest(&mut state.spill) else { return false };
        if take(state, false).is_err() {
            return false;
        }
        state.cache.clear();
        let log = &mut state.log;
        log.set_uptime(io_local_hal::time::now_ms());
        match log.append(&mut Chip, &state.spill) {
            Ok(_) => {
                stored(number);
                true
            }
            Err(_) => false,
        }
    })
    .unwrap_or(false)
}

/// Stores one microphone block. See the API note for what the cursor is.
pub fn append(block: &[u8; PAGE]) -> Result<u32, Error> {
    writing(|log| log.append(&mut Chip, block))
}

pub fn read(cursor: u32, out: &mut [u8; PAGE]) -> Result<(), Error> {
    with(|state| {
        if !look(state) {
            return Err(Error::Off);
        }
        state.log_mut().ok_or(Error::Off)?.read(&mut Chip, cursor, out).map_err(Error::from)
    })?
}

pub fn next(cursor: u32) -> Option<u32> {
    with(|state| state.log().and_then(|log| log.next(cursor))).ok().flatten()
}

pub fn oldest() -> Option<u32> {
    with(|state| if look(state) { state.log().and_then(|log| log.oldest()) } else { None }).ok().flatten()
}

pub fn end() -> u32 {
    with(|state| if look(state) { state.log().map_or(0, |log| log.end()) } else { 0 }).unwrap_or(0)
}

pub fn lost() -> u32 {
    with(|state| state.log().map_or(0, |log| log.lost())).unwrap_or(0)
}

/// The phone has everything below `below`. Erases at most one block; true when done. An error: it
/// was not taken (nothing may be written now), and the sound is still there.
pub fn acknowledge(below: u32) -> Result<bool, Error> {
    writing(|log| Ok(log.acknowledge(&mut Chip, below)))
}

/// Erases what is stored, a block a call. Returns true when nothing is left.
pub fn forget() -> bool {
    // Glasses that hold nothing are not written to for the asking.
    if with(|state| look(state) && state.log().is_some_and(|log| log.counts().used == 0)).unwrap_or(false) {
        return true;
    }
    match writing(|log| log.forget(&mut Chip)) {
        Ok(done) => done,
        // Never tested, or no chip: nothing was ever stored.
        Err(Error::Off) => with(|state| !kept(state)).unwrap_or(false),
        Err(_) => false,
    }
}

/// Answers the storage test, status, forget, keep and read requests (`0xF3` kinds 24..=28).
pub fn answer(kind: u32, meta: &[u8], json: &mut heapless::String<192>, data: &mut [u8; io_local_storage::backup::CHUNK]) -> usize {
    let get = |key: &str| io_local_storage::backup::json_u32(meta, key);
    let asked = |key: &str| get(key).unwrap_or(0);
    // With the bone-conduction pickup open the chip is left alone (`wearer::store_waits`): asked
    // again a little later, the pickup is closed.
    let uses_chip = match kind {
        KIND_READ => crate::wearer::open() && oldest().is_some(),
        KIND_KEEP => get("set").is_some() || get("take").is_some(),
        KIND_STATUS => false,
        _ => true,
    };
    if uses_chip && crate::wearer::store_waits() {
        let _ = write!(json, "{{\"ok\":0,\"err\":\"busy\"}}");
        return 0;
    }
    if kind == KIND_READ {
        // What the phone has may go, a block a request, if writing is allowed now. If it is not,
        // the answer says so and the phone says it again later.
        let acked = get("ack").map(acknowledge);
        let size = with(|state| {
            if !look(state) {
                let _ = write!(json, "{{\"ok\":1,\"c\":0,\"off\":0,\"size\":0,\"next\":0,\"end\":0}}");
                return 0;
            }
            let log = &mut state.log;
            if let Some(wall) = get("ws") {
                log.set_wall(io_local_hal::time::now_ms(), wall, asked("wm") as u16);
            }
            audio_log::answer_read(log, &mut Chip, &mut state.cache, asked("c"), asked("off"), json, data)
        })
        .unwrap_or_else(|_| {
            let _ = write!(json, "{{\"ok\":0,\"err\":\"busy\"}}");
            0
        });
        if let Some(result) = acked {
            audio_ack::add(json, &result);
        }
        return size;
    }
    let _ = match kind {
        KIND_KEEP => with(|state| {
            let result = match get("set") {
                Some(on) => keep(state, on == 1).map(|done| (on == 1, done)),
                None => {
                    look(state);
                    // `take`: the area for dashboards and settings, whether or not sound is kept.
                    let taken = if asked("take") == 1 { take_area(state) } else { Ok(()) };
                    taken.map(|()| (keeps(state), true))
                }
            };
            // `area`: the glasses may store in it; `dash`: how many of the dashboards' four blocks
            // the block map has not replaced; `not`: why nothing may be written now, if so.
            match result {
                Ok((on, done)) => write!(
                    json,
                    "{{\"ok\":1,\"keep\":{},\"done\":{},\"tested\":{},\"chip\":{},\"area\":{},\"dash\":{},\"not\":\"{}\"",
                    keeps(state) as u8, (done && keeps(state) == on) as u8, tested(state) as u8, (CHIP.load(Ordering::Relaxed) == 1 && UNLOCKED.load(Ordering::Relaxed)) as u8,
                    (CHIP.load(Ordering::Relaxed) == 1 && ours(state)) as u8, state.dash_reserve.iter().filter(|&&usable| usable).count(), refused(state).unwrap_or("")
                ),
                Err(why) => write!(json, "{{\"ok\":1,\"keep\":{},\"done\":1,\"why\":\"{}\"", keeps(state) as u8, why),
            }
            .and_then(|()| write_end(json))
        })
        .unwrap_or_else(|_| write!(json, "{{\"ok\":0,\"err\":\"busy\"}}")),
        KIND_TEST => match with(|state| test_step(state, asked("again") == 1, asked("any") == 1, asked("dash") == 1)) {
            Ok(()) => with(|state| test_report(state, json)).unwrap_or(Ok(())),
            Err(_) => write!(json, "{{\"ok\":0,\"err\":\"busy\"}}"),
        },
        KIND_STATUS => with(|state| {
            let usable = look(state) && UNLOCKED.load(Ordering::Relaxed);
            let counts = state.log().map(|log| log.counts()).unwrap_or_default();
            let (first, end) = state.log().map_or((0, 0), |log| (log.oldest().unwrap_or(log.end()), log.end()));
            write!(
                json,
                "{{\"ok\":1,\"chip\":{},\"tested\":{},\"blocks\":{},\"used\":{},\"bad\":{},\"written\":{},\"lost\":{},\"erases\":{},\"fixed\":{},\"first\":{},\"end\":{}}}",
                usable as u8, (tested(state) || kept(state)) as u8, counts.blocks, counts.used, counts.bad, counts.written, counts.lost, counts.erases, counts.corrected, first, end
            )
        })
        .unwrap_or(Ok(())),
        KIND_FORGET => write!(json, "{{\"ok\":1,\"done\":{}}}", forget() as u8),
        _ => write!(json, "{{\"ok\":0,\"err\":\"unsupported\"}}"),
    };
    0
}

/// `any` and `dash` are for a new test: a block with something in it may be used if none is blank
/// (the wearer has given the area up); and only the dashboards' four blocks are to be tested.
/// Not `any` while sound is kept, nor `dash` once the area is io-local's: what is there then is the
/// wearer's.
fn test_step(state: &mut State, again: bool, any: bool, dash: bool) {
    if state.has_test && !state.test.finished() {
        let test = &mut state.test;
        let mut clock = || embassy_time::Instant::now().as_micros();
        let tries = test.tries;
        let phase = test.step(&mut Chip, &mut clock);
        if test.tries != tries && let Some((why, block, page)) = test.last {
            crate::log_println!("[STORE] test: block {} did not do: {} at page {}", block, why, page);
        }
        match phase {
            TestPhase::Passed => {
                PASSED.store(true, Ordering::Relaxed);
                set_note(NOTE_PASSED, test.block() as u32);
                crate::log_println!("[STORE] test passed: block {} erase {} us, program {} us, {} pages corrected", test.block(), test.erase_us, test.program_us, test.corrected);
            }
            TestPhase::Failed(why, page) => {
                set_note(NOTE_FAILED, test.block() as u32);
                crate::log_println!("[STORE] test failed: {} at block {} page {}", why, test.block(), page);
            }
            TestPhase::Erase => set_note(NOTE_RUNNING, test.block() as u32),
            _ => {}
        }
        return;
    }
    if state.has_test && !again {
        // Finished: the answer is repeated until a new test is asked for.
        return;
    }
    // A new test. Refused if the last one was cut short by a restart, unless told to go again.
    let (was, block) = note();
    if was == NOTE_RUNNING {
        set_note(NOTE_CUT_SHORT, block);
    }
    state.has_test = false;
    if (note().0 == NOTE_CUT_SHORT && !again) || refused(state).is_some() {
        return;
    }
    if let Some((blocks, count)) = ring() {
        // Never one of the eight blocks set aside for dashboards and saved settings (they are
        // the list's last).
        let from = |first: u16| blocks[..count].iter().filter(|&&block| block < first).count();
        let range = if dash && !ours(state) { from(DASH_FIRST)..from(RESERVE_FIRST) } else { 0..from(DASH_FIRST) };
        state.test.reset(&blocks[range], any && !kept(state));
        state.has_test = true;
    }
}

fn test_report(state: &mut State, json: &mut heapless::String<192>) -> core::fmt::Result {
    let Some(test) = state.test() else {
        let why = if note().0 == NOTE_CUT_SHORT {
            "the glasses restarted during the last test"
        } else {
            refused(state).unwrap_or_else(why_not_usable)
        };
        crate::log_println!("[STORE] test not made: {}, block {}", why, note().1);
        write!(json, "{{\"ok\":1,\"done\":1,\"pass\":0,\"why\":\"{}\",\"block\":{}", why, note().1)?;
        return write_end(json);
    };
    // A lock that came back fails every erase: that is the reason, not the block.
    let locked = !UNLOCKED.load(Ordering::Relaxed);
    match test.phase() {
        TestPhase::Passed => write!(
            json,
            "{{\"ok\":1,\"done\":1,\"pass\":1,\"block\":{},\"eraseUs\":{},\"programUs\":{},\"fixed\":{}}}",
            test.block(), test.erase_us, test.program_us, test.corrected
        ),
        TestPhase::Failed(why, page) => write!(
            json,
            "{{\"ok\":1,\"done\":1,\"pass\":0,\"why\":\"{}\",\"block\":{},\"page\":{},\"tried\":{}",
            if locked { LOCKED } else { why }, test.block(), page, test.tries
        )
        .and_then(|()| write_end(json)),
        phase => write!(json, "{{\"ok\":1,\"done\":0,\"phase\":\"{}\",\"block\":{},\"page\":{}}}", phase.name(), test.block(), test.page()),
    }
}

/// Where the maker's package ends on the chip, if one lies there checked: the way back to stock. All of it is left
/// alone, stock's filesystem root too. 0: there is none.
#[cfg(feature = "new-switcher")]
fn package_end() -> u32 {
    io_local_boot::records::package_end_block()
}
