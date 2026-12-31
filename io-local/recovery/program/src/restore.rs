//! Back to stock: by the maker's updater, or written by copy A itself.

use super::*;
use io_local_storage::{LfsVolume, NandBbt, NandFlash, NandPartitionReader};
use recovery_chip::{flash_is, flash_read, r32};
use recovery_package::{Checked, Known, MAIN, STOCK_1_0_8_22};
use recovery_restore::{Flash, Now as State, Restore, Space, Stopped, Why, approval};

static mut SPACE: Space = Space::new();
/// Stock's image for the second core, with the maker's word. Both ways back count on it, and neither writes it.
const SECOND_CORE: u32 = 0xDE_0000;
const MAGIC: u32 = 0xBE57_EC1C;

struct Chip<'a>(&'a Checked);

impl Flash for Chip<'_> {
    fn erase(&mut self, sector: u32) -> bool {
        flash(|| recovery_chip::stock_erase(self.0, sector))
    }
    fn program(&mut self, at: u32, data: &[u8]) -> bool {
        flash(|| recovery_chip::stock_program(self.0, at, data))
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

fn program() -> Known<'static> {
    *STOCK_1_0_8_22.images.iter().find(|image| image.name == MAIN).unwrap()
}

/// What has to be so before stock is touched, for either way.
fn fit() -> Result<(), Answer> {
    if r32(recovery_chip::FLASH + SECOND_CORE) != MAGIC {
        Err(Answer::SecondCore)
    } else if !charger::fit() {
        Err(Answer::Battery)
    } else {
        Ok(())
    }
}

pub fn by_the_updater() -> Answer {
    if let Err(why) = fit() {
        return why;
    }
    if nand::check_all().is_none() {
        return Answer::Package;
    }
    asked(Request::BackToStock)
}

/// Check, write down that it begins, restart. The work is done by [`go_on`], so that there is one way only,
/// whether it is the first start or one after a power cut.
pub fn begin() -> Answer {
    if recovery_chip::running_copy() != Copy::A {
        return Answer::No;
    }
    if let Err(why) = fit() {
        return why;
    }
    let approvals = [approval(APPROVED)];
    if Restore::new(program(), &approvals, unsafe { &mut *core::ptr::addr_of_mut!(SPACE) }).is_err() {
        return Answer::NotApproved;
    }
    let Some(right) = nand::check_all() else { return Answer::Package };
    if !allowed(&mut { NOW }, Copy::A, PROVEN.load(Relaxed), Request::WriteStock) {
        return Answer::No;
    }
    let begun = flash(|| {
        // First io-local's tries, or a cut would start io-local with the mark still there.
        for at in [place::IO_LOCAL_TRIES, place::IO_LOCAL_TRIES + 0x200] {
            if (0..4).all(|n| r32(recovery_chip::FLASH + at + 4 * n) == recovery_choice::BLANK) && !recovery_chip::use_up(at, [0; 3]) {
                return false;
            }
        }
        recovery_chip::restoring_begins(&right)
    });
    if begun {
        io_local_boot::soc_reset(false)
    }
    Answer::No
}

/// Write stock back. Comes back only if it could not, and then the recovery stays reachable.
pub async fn go_on() {
    // Not now: the mark stays, and the next start tries again.
    if fit().is_err() {
        return;
    }
    // At every start again: what is on the NAND may have changed. `Restore` sums up what it reads once more.
    let Some(right) = nand::checked(|_, right| right) else {
        let _ = flash(|| recovery_chip::forget(place::PACKAGE));
        return;
    };
    match write(&right).await {
        Ok(()) | Err(Stopped { cleared: true, .. }) => io_local_boot::soc_reset(false),
        Err(_) => {
            let _ = flash(recovery_chip::restoring_is_over);
        }
    }
}

async fn write(right: &Checked) -> Result<(), Stopped> {
    let stopped = |why| Stopped { why, cleared: false };
    let (space, sector) = unsafe { (&mut *core::ptr::addr_of_mut!(SPACE), &mut *core::ptr::addr_of_mut!(SECTOR)) };
    let approvals = [approval(APPROVED)];
    let mut restore = Restore::new(program(), &approvals, space).map_err(stopped)?;
    let mut chip = Chip(right);
    let read = stopped(Why::Pieces);
    let flash = NandFlash::new();
    let table = NandBbt::load(&flash).map_err(|_| read)?;
    let volume = LfsVolume::mount(NandPartitionReader::data(&flash, &table)).map_err(|_| read)?;
    let mut file = volume.seq_cursor(volume.open("ota/nuttx_ap.bin").map_err(|_| read)?);
    loop {
        let count = file.read_next(&volume, sector).map_err(|_| read)?;
        if restore.next(&mut chip, &sector[..count])? == State::Done {
            return Ok(());
        }
        Timer::after(Duration::from_micros(100)).await;
    }
}
