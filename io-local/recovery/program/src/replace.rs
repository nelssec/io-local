//! The other recovery copy, written by this one. The image comes as a new io-local does, into the same memory.

use super::*;
use recovery_choice::{Facts, Program};
use recovery_chip::{flash_is, flash_read};
use recovery_restore::replace::{Replace, approval};
use recovery_restore::{Flash, Now as State, Why};

/// Sectors written, and how many there are. (0, 0): nothing is being written.
static DONE: AtomicU32 = AtomicU32::new(0);
static OF: AtomicU32 = AtomicU32::new(0);

pub fn progress() -> (u32, u32) {
    (DONE.load(Relaxed), OF.load(Relaxed))
}

/// The checksum in a copy's header if the copy is whole, else 0.
pub fn sum_of(copy: Copy) -> u32 {
    let program = Program::Recovery(copy);
    if { NOW }.whole(program) { recovery_chip::r32(recovery_chip::FLASH + program.image().base + 0x20) } else { 0 }
}

struct Chip(Copy);

impl Flash for Chip {
    fn erase(&mut self, sector: u32) -> bool {
        flash(|| recovery_chip::copy_erase(self.0, sector))
    }
    fn program(&mut self, at: u32, data: &[u8]) -> bool {
        flash(|| recovery_chip::copy_program(self.0, at, data))
    }
    fn is(&self, at: u32, data: &[u8]) -> bool {
        flash_is(at, data)
    }
    fn read(&self, at: u32, to: &mut [u8]) {
        flash_read(at, to);
    }
    fn alive(&mut self) {
        alive();
    }
}

pub async fn the_other(crc32: u32) -> Answer {
    // Nothing else goes into that memory until this is over.
    let Some(image) = update::lend(crc32) else { return Answer::Image };
    let answer = match write(image).await {
        Ok(()) => Answer::Done,
        Err(why) => why,
    };
    OF.store(0, Relaxed);
    DONE.store(0, Relaxed);
    update::give_back();
    answer
}

async fn write(image: &[u8]) -> Result<(), Answer> {
    let running = recovery_chip::running_copy();
    let other = running.other();
    if !charger::fit() {
        return Err(Answer::Battery);
    }
    // Every start this copy has is needed from here on: until the other one is whole there is no other.
    if PROVEN.load(Relaxed) && recovery_choice::starts(&NOW, running).0 != 0 {
        flash(|| recovery_chip::forget(running.starts_at()));
    }
    if !allowed(&mut { NOW }, running, PROVEN.load(Relaxed), Request::Replace(other)) {
        return Err(Answer::No);
    }
    let approvals = [approval(COPY_B_APPROVED)];
    let approvals: &[_] = if other == Copy::B { &approvals } else { &[] };
    let sector = unsafe { &mut *core::ptr::addr_of_mut!(SECTOR) };
    let mut replace = Replace::new(other, image, approvals, sector).map_err(|why| if why == Why::Size { Answer::Image } else { Answer::NotApproved })?;
    OF.store(replace.rounds(), Relaxed);
    let mut chip = Chip(other);
    while replace.next(&mut chip).map_err(|_| Answer::Broken)? == State::More {
        DONE.fetch_add(1, Relaxed);
        // The radio has its turn: the phone can ask how far it is.
        Timer::after(Duration::from_millis(2)).await;
    }
    // Its failed starts were the old one's.
    if sum_of(other) == 0 || !flash(|| recovery_chip::forget(other.starts_at())) {
        return Err(Answer::Broken);
    }
    Ok(())
}
