//! The few registers the switcher and the recovery program touch themselves.
//!
//! The flash sequences are the ones io-local already uses on the glasses (`io-local-mux`,
//! `io-local-boot`). The memory power-on makes the same register accesses as stock 1.0.8.22 at
//! 0x101960F8 and BOOT2 at file offset 0x5B34; `tools/test_switcher.py` compares them.
#![no_std]

use core::ptr::{read_volatile, write_volatile};
use recovery_choice::{BLANK, Copy, Facts, PACKAGE_READY, PackageIsRight, Program, RESTORING, flag, place};

/// The flash as data, past the cache.
pub const FLASH: u32 = 0x3000_0000;
/// The flash as code.
pub const CODE: u32 = 0x1000_0000;

/// A word in ordinary memory that lives through a restart by the watchdog. io-local and today's
/// switcher use the same one.
pub const GUARD: u32 = 0x202E_00F0;
pub const GUARD_WRITING: u32 = 0xB007_DEAD;
pub const GUARD_DONE: u32 = 0x4F52_4E47;

const CMU: u32 = 0x4000_0000;
const AON: u32 = 0x4008_0000;
const WATCHDOG: u32 = 0x4008_2000;
const POWER: u32 = 0x4008_5000;
const TICKS_6_MHZ: u32 = CMU + 0x288;
const NOR: u32 = 0x4019_0000;
const CMD: u32 = NOR;
const MODE: u32 = NOR + 0x04;
const TX: u32 = NOR + 0x08;
const STATUS: u32 = NOR + 0x0C;
const RX: u32 = NOR + 0x10;
const CLEAR: u32 = NOR + 0x18;
const HIGH_ADDRESS: u32 = NOR + 0x30;
const BUS: u32 = NOR + 0x34;
const CHIPS: u32 = NOR + 0x204;
const BOTH_DIES: u32 = 1 << 19;
const TO_EACH_DIE: u32 = 1 << 21;
const CONTINUOUS_READ: u32 = 1 << 25;
const SPINS: u32 = 4_000_000;

#[inline(always)]
pub fn r32(address: u32) -> u32 {
    unsafe { read_volatile(address as *const u32) }
}

#[inline(always)]
pub fn w32(address: u32, value: u32) {
    unsafe { write_volatile(address as *mut u32, value) }
}

#[inline(always)]
fn w8(address: u32, value: u8) {
    unsafe { write_volatile(address as *mut u8, value) }
}

#[inline(always)]
pub fn barrier() {
    unsafe { core::arch::asm!("dsb sy", "isb", options(nostack, preserves_flags)) }
}

#[inline(always)]
pub fn ticks() -> u32 {
    r32(TICKS_6_MHZ)
}

/// 16384 ticks a second; the first end is ignored (interrupts are off), the second restarts the
/// chip. So `ticks` is half of the time there is.
#[inline(always)]
pub fn watchdog(ticks: u32) {
    w32(WATCHDOG + 0xC00, 0x1ACC_E551);
    w32(WATCHDOG, ticks);
    w32(WATCHDOG + 0x0C, 1);
    w32(WATCHDOG + 0x08, 3);
    w32(WATCHDOG + 0xC00, 1);
    let _ = r32(WATCHDOG + 0xC00);
    barrier();
}

/// Switch on the memory banks the programs use. On the always-on stack only.
pub fn memory_on() {
    const KEYS: [u32; 5] = [0xCAFE_03F7, 0xCAFE_02F7, 0xCAFE_02F3, 0xCAFE_02F1, 0xCAFE_02F0];
    let pause = || {
        let _ = r32(POWER);
        barrier();
        let start = r32(AON + 0x50);
        while r32(AON + 0x50).wrapping_sub(start) < 16 {}
    };
    let state = r32(POWER + 0x44);
    for (bit, key) in [3, 8, 2, 1, 0].into_iter().zip(KEYS) {
        if state >> bit & 1 != 0 {
            w32(POWER + 0x44, key);
            if key & 4 != 0 && bit != 2 {
                pause();
            }
        }
    }
    let _ = r32(POWER);
    barrier();
    w32(AON + 0x04, 0x80);
    w32(AON + 0xA0, 0x1_1000);
    let _ = r32(AON);
    w32(AON + 0xCC, 0x100);
    let _ = r32(AON);
    for bank in [0x4_1000, 0x5_1000, 0x4_3000, 0x4_5000, 0x4_7000, 0x4_9000, 0x4_B000, 0x4_D000, 0x4_F000, 0x5_3000] {
        w32(0x5000_0000 + bank, r32(0x5000_0000 + bank) | 0x200);
    }
    barrier();
    let set = |register, clear: u32, bits| w32(AON + register, r32(AON + register) & !clear | bits);
    set(0xDC, 0, 0);
    set(0xE0, 0xFF_FFFF, 0x24_9249);
    set(0x17C, 0xFF_FFFF, 0x24_9249);
    set(0x198, 0, 0);
    set(0xDC, 0xFF_FFFF, 0);
    barrier();
}

/// Copy the flash routines to the fast memory: while the flash is busy no code can run from it.
///
/// # Safety
/// The three symbols come from the linker script, and the memory must be on.
pub unsafe fn load_fast_code() {
    unsafe extern "C" {
        static mut __sitcm: u32;
        static __eitcm: u32;
        static __siitcm: u32;
    }
    unsafe {
        let (mut to, end, mut from) = (&raw mut __sitcm, &raw const __eitcm, &raw const __siitcm);
        while to.cast_const() < end {
            write_volatile(to, read_volatile(from));
            to = to.add(1);
            from = from.add(1);
        }
    }
    drop_code_cache();
}

fn drop_code_cache() {
    barrier();
    w32(0xE000_EF50, 0);
    barrier();
}

#[inline(always)]
fn idle() -> bool {
    let mut spins = SPINS;
    while r32(STATUS) & 1 != 0 {
        spins -= 1;
        if spins == 0 {
            return false;
        }
    }
    true
}

#[inline(always)]
fn leave_continuous_read(mode: u32, chips: u32, dual: bool) -> bool {
    if mode & CONTINUOUS_READ == 0 {
        return true;
    }
    if dual {
        w32(CHIPS, chips | BOTH_DIES | TO_EACH_DIE);
    }
    w32(MODE, mode & !CONTINUOUS_READ);
    if !idle() {
        return false;
    }
    w32(MODE, r32(MODE) & !0xFF0);
    if !idle() {
        return false;
    }
    w32(CLEAR, 1);
    if !idle() {
        return false;
    }
    w32(MODE, r32(MODE) & !(0x1FFF << 12) & !1 | 4 << 12);
    w32(CMD, 0xEB);
    if !idle() {
        return false;
    }
    w32(CLEAR, 1);
    idle()
}

#[inline(always)]
fn received() -> Option<u32> {
    let mut spins = SPINS;
    while r32(STATUS) & 8 != 0 {
        spins -= 1;
        if spins == 0 {
            return None;
        }
    }
    Some(r32(RX))
}

/// Wait until the flash itself is done, at most `limit` ticks of 6 MHz.
#[inline(always)]
fn finished(dual: bool, limit: u32) -> bool {
    let start = r32(TICKS_6_MHZ);
    let mut spins = SPINS;
    while r32(TICKS_6_MHZ).wrapping_sub(start) < 450 * 6 && spins > 0 {
        spins -= 1;
    }
    loop {
        if !idle() {
            return false;
        }
        w32(CLEAR, 3);
        if !idle() {
            return false;
        }
        w32(MODE, r32(MODE) & !(0x1FFF << 12) | 1);
        w32(CMD, 0x05 | 0x100 | (if dual { 2 } else { 1 }) << 13);
        let Some(mut status) = received() else { return false };
        if dual {
            // Both chips' answers are in the second byte.
            let Some(both) = received() else { return false };
            status = both & 0x11;
        }
        if !idle() {
            return false;
        }
        w32(MODE, r32(MODE) & !1);
        if status & 0x11 == 0 {
            return true;
        }
        if r32(TICKS_6_MHZ).wrapping_sub(start) > limit {
            return false;
        }
    }
}

/// One change of the flash: program four words, or erase the 8 KiB sector (`erase`). Runs from
/// the fast memory and must not touch the flash: no calls, no constants from there.
#[unsafe(link_section = ".itcm")]
#[inline(never)]
extern "C" fn change(offset: u32, words: &[u32; 4], erase: bool) -> bool {
    let (bus, mode, chips) = (r32(BUS), r32(MODE), r32(CHIPS));
    let dual = chips & BOTH_DIES != 0;
    w32(BUS, bus | 0x100); // nobody else reads the flash now
    let mut ok = idle() && leave_continuous_read(mode, chips, dual);
    if ok && erase {
        // On a single chip the smallest erase is 4 KiB, so two of them.
        let mut at = offset;
        while ok && at < offset + place::SECTOR {
            if dual {
                w32(CHIPS, chips | BOTH_DIES | TO_EACH_DIE);
            }
            w32(MODE, r32(MODE) & !1);
            w32(CMD, 0x06);
            ok = idle();
            if ok {
                w32(HIGH_ADDRESS, 0);
                w32(CMD, 0x20 | at << 8);
                ok = finished(dual, 600 * 6000);
            }
            at += if dual { 0x2000 } else { 0x1000 };
        }
    } else if ok {
        if dual {
            w32(CHIPS, (chips | BOTH_DIES) & !TO_EACH_DIE);
        }
        w32(CLEAR, 2);
        ok = idle();
        if ok {
            w32(MODE, r32(MODE) & !(0x1FFF << 12) & !1 | 16 << 12);
            let mut i = 0;
            while i < 16 {
                w8(TX, unsafe { read_volatile(words.as_ptr().cast::<u8>().add(i)) });
                i += 1;
            }
            w32(CMD, 0x06);
            ok = idle();
        }
        if ok {
            w32(HIGH_ADDRESS, 0);
            w32(CMD, 0x02 | offset << 8);
            ok = finished(dual, 100 * 6000);
        }
    }
    let _ = idle();
    w32(CHIPS, chips);
    w32(MODE, mode & !(1 | CONTINUOUS_READ | 0xFF0));
    let _ = idle();
    w32(BUS, bus);
    barrier();
    ok
}

/// Program `length` bytes of one page from `data` in ordinary
/// memory. Runs from the fast memory, as [`change`] does, and must not touch the flash either.
/// The order for a full page is `itcm_program_page`'s in `io-local-boot`, proven there by io-local's updates.
#[unsafe(link_section = ".itcm")]
#[inline(never)]
extern "C" fn change_page(offset: u32, data: *const u8, length: u32) -> bool {
    let (bus, mode, chips) = (r32(BUS), r32(MODE), r32(CHIPS));
    let dual = chips & BOTH_DIES != 0;
    w32(BUS, bus | 0x100);
    let mut ok = idle() && leave_continuous_read(mode, chips, dual);
    if ok {
        if dual {
            w32(CHIPS, (chips | BOTH_DIES) & !TO_EACH_DIE);
        }
        w32(CLEAR, 2);
        ok = idle();
    }
    if ok {
        w32(MODE, r32(MODE) & !(0x1FFF << 12) & !1 | length << 12);
        // As much as fits first, then the command, then the rest as room appears.
        let (mut sent, mut started) = (0, false);
        while ok && (sent < length || !started) {
            let mut spins = SPINS;
            let mut room = r32(STATUS) >> 9 & 0x1F;
            while room == 0 && spins > 0 {
                spins -= 1;
                room = r32(STATUS) >> 9 & 0x1F;
            }
            ok = room > 0;
            while room > 0 && sent < length {
                w8(TX, unsafe { read_volatile(data.add(sent as usize)) });
                sent += 1;
                room -= 1;
            }
            if ok && !started {
                started = true;
                w32(CMD, 0x06);
                ok = idle();
                w32(HIGH_ADDRESS, 0);
                w32(CMD, 0x02 | offset << 8);
            }
        }
        ok &= finished(dual, 100 * 6000);
    }
    let _ = idle();
    w32(CHIPS, chips);
    w32(MODE, mode & !(1 | CONTINUOUS_READ | 0xFF0));
    let _ = idle();
    w32(BUS, bus);
    barrier();
    ok
}

/// While a change is under way the guard word says so. If the chip hangs in it, the next start
/// sees that and keeps away from writing.
fn guarded(offset: u32, words: &[u32; 4], erase: bool) -> bool {
    under_guard(offset, 32, || change(offset, words, erase))
}

fn under_guard(offset: u32, length: u32, change: impl FnOnce() -> bool) -> bool {
    let set = |value| {
        w32(GUARD, value);
        barrier();
        w32(0xE000_EF68, GUARD & !0x1F); // out of the cache, so it lives through the restart
        barrier();
    };
    set(GUARD_WRITING);
    let ok = change();
    drop_code_cache();
    let mut line = offset & !0x1F;
    while line < offset + length {
        w32(0xE000_EF5C, FLASH + line);
        line += 32;
    }
    barrier();
    set(GUARD_DONE);
    ok
}

/// The only places these programs ever program, 16 bytes at a time.
fn is_record(offset: u32) -> bool {
    let sectors = [place::IO_LOCAL_TRIES, place::STARTS_A, place::STARTS_B, place::PACKAGE, place::TURN];
    offset.is_multiple_of(16) && sectors.contains(&(offset & !(place::SECTOR - 1)))
}

fn program(offset: u32, words: [u32; 4]) -> bool {
    guarded(offset, &words, false) && (0..4).all(|i| r32(FLASH + offset + 4 * i) == words[i as usize])
}

/// Use up a record. True when it reads back as used.
pub fn use_up(offset: u32, note: [u32; 3]) -> bool {
    is_record(offset) && program(offset, [0, note[0], note[1], note[2]])
}

/// Make a sector of records blank again.
pub fn forget(sector: u32) -> bool {
    is_record(sector)
        && sector.is_multiple_of(place::SECTOR)
        && guarded(sector, &[0; 4], true)
        && (0..place::SECTOR / 4).all(|i| r32(FLASH + sector + 4 * i) == BLANK)
}

/// Write down that the package on the NAND has been read back and is right.
/// `_right` is what `recovery_package::check` gives, so it cannot be written without the check.
pub fn package_is_ready(_right: &impl PackageIsRight) -> bool {
    program(place::PACKAGE, [PACKAGE_READY[0], PACKAGE_READY[1], BLANK, BLANK])
}

/// Write down that recovery A is writing stock back, so that it goes on after a restart.
pub fn restoring_begins(_right: &impl PackageIsRight) -> bool {
    program(place::RESTORING, [RESTORING[0], RESTORING[1], BLANK, BLANK])
}

/// It is not any more. The package stays as it is.
pub fn restoring_is_over() -> bool {
    program(place::RESTORING, [0; 4])
}

/// Give `copy` the next start, once.
pub fn give_turn(copy: Copy) -> bool {
    let blank = (0..4).all(|n| r32(FLASH + place::TURN + 4 * n) == BLANK);
    let words = copy.turn();
    (blank || forget(place::TURN)) && program(place::TURN, [words[0], words[1], BLANK, BLANK])
}

/// The switcher, before the start that was given away.
pub fn turn_is_over() -> bool {
    program(place::TURN, [0; 4])
}

/// `at` and `length` lie in the place of `copy`, and it is not the one that runs.
fn is_copys(copy: Copy, at: u32, length: u32) -> bool {
    let image = Program::Recovery(copy).image();
    copy != running_copy() && at >= image.base && length <= image.size && at - image.base <= image.size - length
}

/// Erase one sector of the other recovery copy.
pub fn copy_erase(copy: Copy, sector: u32) -> bool {
    is_copys(copy, sector, place::SECTOR) && sector.is_multiple_of(place::SECTOR) && guarded(sector, &[0; 4], true)
}

/// Program a piece of the other recovery copy. `data` as for [`stock_program`].
pub fn copy_program(copy: Copy, at: u32, data: &[u8]) -> bool {
    is_copys(copy, at, data.len() as u32) && pages(at, data)
}

/// Stock's program area, where only a checked package may be written: `at` and `length` lie in it.
fn is_stocks(at: u32, length: u32) -> bool {
    at >= place::FIRST_SECTOR && at < place::SWITCHER + place::SWITCHER_SIZE && length <= place::SWITCHER + place::SWITCHER_SIZE - at
}

/// Erase one sector for stock's program.
pub fn stock_erase(_right: &impl PackageIsRight, sector: u32) -> bool {
    is_stocks(sector, place::SECTOR) && sector.is_multiple_of(place::SECTOR) && guarded(sector, &[0; 4], true)
}

/// Program a piece of stock. `data` lies in ordinary memory and stays inside one page.
pub fn stock_program(_right: &impl PackageIsRight, at: u32, data: &[u8]) -> bool {
    is_stocks(at, data.len() as u32) && pages(at, data)
}

fn pages(at: u32, data: &[u8]) -> bool {
    let page = if r32(CHIPS) & BOTH_DIES != 0 { 512 } else { 256 };
    let length = data.len() as u32;
    let in_flash = [FLASH, CODE].iter().any(|from| (*from..*from + 0x100_0000).contains(&(data.as_ptr() as u32)));
    if in_flash || length == 0 || at % 512 + length > 512 {
        return false;
    }
    data.chunks(page).zip((at..).step_by(page)).all(|(piece, at)| {
        let length = piece.len() as u32;
        under_guard(at, length, || change_page(at, piece.as_ptr(), length))
    })
}

pub fn flash_is(at: u32, data: &[u8]) -> bool {
    let (words, rest) = data.as_chunks::<4>();
    let from = FLASH + at;
    words.iter().zip((from..).step_by(4)).all(|(word, at)| r32(at) == u32::from_le_bytes(*word))
        && rest.iter().zip(from + data.len() as u32 - rest.len() as u32..).all(|(byte, at)| unsafe { read_volatile(at as *const u8) } == *byte)
}

pub fn flash_read(at: u32, to: &mut [u8]) {
    for (byte, at) in to.iter_mut().zip(FLASH + at..) {
        *byte = unsafe { read_volatile(at as *const u8) };
    }
}

/// End a trial of the new switcher (`NEW_SWITCHER_ON_TRIAL`): the maker's flag then reads as confirmed.
pub fn confirm_switch() -> bool {
    let at = |n| r32(FLASH + flag::RECORD + n);
    at(0) != flag::MAGIC || at(4) != flag::PEND || guarded(flag::RECORD, &flag::CONFIRMED, false) && at(4) == 0
}

/// Clear the maker's word, so that BOOT2 starts the updater. The other 12 bytes stay.
pub fn give_up_program_area() -> bool {
    program(place::FIRST_SECTOR, [0, BLANK, BLANK, BLANK])
}

pub fn magic_is_gone() -> bool {
    r32(FLASH + place::FIRST_SECTOR) == 0
}

/// The flash and the last start, for [`recovery_choice::choose`].
pub struct Now {
    pub writing_fails: bool,
}

impl Facts for Now {
    fn word(&self, offset: u32) -> u32 {
        r32(FLASH + offset)
    }

    fn whole(&mut self, program: Program) -> bool {
        whole(program)
    }

    fn writing_fails(&self) -> bool {
        self.writing_fails
    }
}

/// Where a program is entered: 20 bytes into it, as Thumb code.
pub const fn entry(program: Program) -> u32 {
    CODE + program.image().base + 0x15
}

/// Magic at 0, length at 8, CRC-32 at 0x20 over everything but itself, start address at 0x64.
/// The same header as io-local's.
pub fn whole(program: Program) -> bool {
    let image = program.image();
    let base = FLASH + image.base;
    let length = r32(base + 8);
    if r32(base) != image.magic || !(0x400..=image.size).contains(&length) || !length.is_multiple_of(4) || r32(base + 0x64) != entry(program) {
        return false;
    }
    watchdog(65_535);
    let mut crc = u32::MAX;
    for at in (0..length).step_by(4).filter(|at| *at != 0x20) {
        crc = crc_word(crc, r32(base + at));
    }
    !crc == r32(base + 0x20)
}

fn crc_word(mut crc: u32, word: u32) -> u32 {
    const TABLE: [u32; 16] = {
        let mut table = [0; 16];
        let mut n = 0;
        while n < 16 {
            let mut value = n as u32;
            let mut bit = 0;
            while bit < 4 {
                value = if value & 1 != 0 { value >> 1 ^ 0xEDB8_8320 } else { value >> 1 };
                bit += 1;
            }
            table[n] = value;
            n += 1;
        }
        table
    };
    #[inline(always)]
    fn two(crc: u32) -> u32 {
        let crc = crc >> 4 ^ TABLE[(crc & 15) as usize];
        crc >> 4 ^ TABLE[(crc & 15) as usize]
    }
    crc ^= word;
    crc = two(two(two(two(crc)))); // written out: this is nearly all the time a start takes
    crc
}

/// The copy that is running, from where its code lies.
pub fn running_copy() -> Copy {
    let here = running_copy as *const () as u32;
    if here >= CODE + place::RECOVERY_A { Copy::A } else { Copy::B }
}

/// Restart the whole chip, not into the updater. The watchdog does it if the rest does not.
pub fn restart() -> ! {
    unsafe { core::arch::asm!("cpsid i", options(nostack)) };
    watchdog(4096);
    w32(AON + 0x38, (r32(AON + 0x38) | 0x1_0000) & !0x80_000F);
    w32(AON + 0xC8, 0x4000);
    barrier();
    w32(0xE000_ED0C, 0x05FA_0004);
    loop {
        barrier();
    }
}
