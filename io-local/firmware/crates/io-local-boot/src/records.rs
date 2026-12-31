//! io-local's records of its starts as the new boot switcher keeps them (`io-local/recovery/choice`), in place of the
//! one latch word of today's. Only with the feature `new-switcher`.
//!
//! The switcher uses up one of two tries before each start of io-local, and io-local gives both back once it has run
//! for a minute. With none left the switcher starts the recovery. A torn record counts as used, there and here.
//!
//! The recovery program is built from this crate too, and io-local may lie in its place while the recovery runs. So
//! everything here first asks which program this is: a crash of the recovery must not cost io-local a try.
use crate::{TO_BLAME, itcm_erase_sector, itcm_program_flight_16b, mpu};
use io_local_pac::read32;
use recovery_choice::{BLANK, Facts, IO_LOCAL_LIMIT, Program, io_local_tries_used, package_ready, place};

const FLASH: u32 = 0x3000_0000;
/// The switcher looks at the first 16 bytes of each half kilobyte.
const TRY: u32 = 0x200;

unsafe extern "C" {
    static _bes_header_entry: u8;
}

struct Now;

impl Facts for Now {
    fn word(&self, offset: u32) -> u32 {
        unsafe { read32(FLASH + offset) }
    }
    fn whole(&mut self, _: Program) -> bool {
        false
    }
    fn writing_fails(&self) -> bool {
        false
    }
}

/// This program was linked for io-local's place, and an io-local lies there.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn runs_from_io_locals_slot() -> bool {
    let slot = Program::IoLocal.image();
    core::ptr::addr_of!(_bes_header_entry) as u32 == 0x1000_0000 + slot.base && Now.word(slot.base) == slot.magic
}

fn use_up(number: u32) {
    let at = place::IO_LOCAL_TRIES + number * TRY;
    if (0..4).all(|n| Now.word(at + 4 * n) == BLANK) {
        mpu::with_nor_ctrl_writable(|| unsafe { itcm_program_flight_16b(at, 0, BLANK, BLANK, BLANK) });
    }
}

/// Give both tries back. Call only once io-local has shown it runs. Returns whether both read as unused.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn rearm_boot_latch() -> bool {
    if !runs_from_io_locals_slot() {
        return false;
    }
    if io_local_tries_used(&Now) != 0 {
        mpu::with_nor_ctrl_writable(|| unsafe { itcm_erase_sector(place::IO_LOCAL_TRIES) });
    }
    io_local_tries_used(&Now) == 0
}

/// `Some(true)` once both tries are given back: whatever happens now, io-local starts again. `Some(false)` before
/// that: one more failure, or this one, ends in the recovery. `None` in a program that is not io-local.
pub fn boot_latch_armed() -> Option<bool> {
    runs_from_io_locals_slot().then(|| io_local_tries_used(&Now) == 0)
}

/// Use up every try, so that the next reset starts the recovery. For a deliberate end of a trial.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn spend_boot_latch() {
    if runs_from_io_locals_slot() {
        (0..IO_LOCAL_LIMIT).for_each(use_up);
    }
}

/// A crash costs a try. In the first minute this start has used one already; later one is used here, which also makes
/// room for the notes of [`record_flight_slot`]. So one crash starts io-local again and the next one soon after it the
/// recovery.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn spend_boot_latch_for_crash() {
    if boot_latch_armed() == Some(true) && TO_BLAME.crash_starts_stock() {
        use_up(0);
    }
}

/// A 16-byte note beside the first try, once in its place until the tries are given back. Only while that try is used
/// up: the sector is erased then before io-local counts as well again.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn record_flight_slot(slot_off: u32, w0: u32, w1: u32, w2: u32, w3: u32) {
    let at = place::IO_LOCAL_TRIES + slot_off;
    let fits = (0x40..=0x130).contains(&slot_off) && slot_off & 0xF == 0;
    if fits && runs_from_io_locals_slot() && Now.word(place::IO_LOCAL_TRIES) != BLANK && Now.word(at) == BLANK {
        mpu::with_nor_ctrl_writable(|| unsafe { itcm_program_flight_16b(at, w0, w1, w2, w3) });
    }
}

/// This start has not shown yet that io-local runs.
pub fn is_mux_trial() -> bool {
    boot_latch_armed() == Some(false)
}

/// io-local in its slot, started by the switcher: the layout an update from the phone is written into.
pub fn is_beside_stock() -> bool {
    runs_from_io_locals_slot()
}

/// Blocks of the storage chip from 465 up to this one hold the maker's package, read back and found right: the way
/// back to stock. Nothing there may be erased or written while its record stands. 0 without one.
pub fn package_end_block() -> u32 {
    if package_ready(&Now) { recovery_choice::PACKAGE_END_BLOCK } else { 0 }
}
