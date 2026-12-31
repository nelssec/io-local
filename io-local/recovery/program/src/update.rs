//! A new io-local, as io-local itself takes one: into memory, checked, written in one go.

#[cfg(feature = "replace")]
use super::{AtomicBool, Relaxed};
use core::fmt::Write;
use heapless::String;
use io_local_boot::fast_ota::{FAST_OTA_EXPECTED_TRAMP, FAST_OTA_MAGIC, FAST_OTA_MIN_SIZE, FAST_OTA_SLOT_MAX, commit_and_reboot, compute_io_local_payload_crc32};

const MOST: usize = FAST_OTA_SLOT_MAX as usize;
static mut STAGED: [u8; MOST] = [0; MOST];

/// What is in it. The radio fills it and a job may borrow it, both in one executor and never within an interrupt.
static mut UPDATE: Update = Update { size: 0, crc32: 0, sha256: [0; 32], have: 0 };
/// A job is reading [`STAGED`]: nothing new goes in, and nothing in it is written as io-local.
#[cfg(feature = "replace")]
static LENT: AtomicBool = AtomicBool::new(false);

pub struct Update {
    size: u32,
    crc32: u32,
    sha256: [u8; 32],
    have: u32,
}

pub fn state() -> &'static mut Update {
    unsafe { &mut *core::ptr::addr_of_mut!(UPDATE) }
}

fn lent() -> bool {
    #[cfg(feature = "replace")]
    return LENT.load(Relaxed);
    #[cfg(not(feature = "replace"))]
    false
}

/// The recovery image that was sent, if all of it is there as it was announced, until [`give_back`].
#[cfg(feature = "replace")]
pub fn lend(crc32: u32) -> Option<&'static [u8]> {
    let staged = state().all().filter(|_| !lent() && state().crc32 == crc32)?;
    LENT.store(true, Relaxed);
    Some(staged)
}

#[cfg(feature = "replace")]
pub fn give_back() {
    LENT.store(false, Relaxed);
}

/// Not io-local-boot's `validate_staged_payload`: that one refuses unless a good start of io-local
/// lies in its slot already, and the recovery is there for when none does.
fn right(data: &[u8], crc32: u32) -> bool {
    let word = |at: usize| data.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    word(0) == FAST_OTA_MAGIC && word(8) as usize == data.len() && word(0x64) == FAST_OTA_EXPECTED_TRAMP
        && word(0x20) == crc32 && compute_io_local_payload_crc32(data) == crc32
}

impl Update {
    /// Everything that was announced, if it came and its SHA-256 is the one announced.
    fn all(&self) -> Option<&'static [u8]> {
        let staged = unsafe { core::slice::from_raw_parts(core::ptr::addr_of!(STAGED) as *const u8, self.size as usize) };
        (self.size != 0 && self.have == self.size && io_local_bt::link_service::sha256(staged) == self.sha256).then_some(staged)
    }
    pub fn begin(&mut self, size: u32, crc32: u32, sha256: &[u8; 32], out: &mut String<160>) {
        if lent() {
            let _ = out.push_str("{\"ok\":0,\"err\":\"busy\"}");
            return;
        }
        let good = (FAST_OTA_MIN_SIZE..=FAST_OTA_SLOT_MAX).contains(&size) && size % 4 == 0;
        *self = Self { size: if good { size } else { 0 }, crc32, sha256: *sha256, have: 0 };
        let _ = write!(out, "{{\"ok\":{},\"max\":{},\"chunk\":200,\"win\":8}}", good as u8, MOST);
    }
    pub fn data(&mut self, offset: u32, data: &[u8], want_ack: bool, out: &mut String<128>) -> bool {
        io_local_boot::watchdog_feed();
        let end = offset.saturating_add(data.len() as u32);
        let next = !lent() && offset == self.have && end <= self.size;
        if next {
            let to = core::ptr::addr_of_mut!(STAGED) as *mut u8;
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), to.add(offset as usize), data.len()) };
            self.have = end;
        }
        let _ = write!(out, "{{\"ok\":{},\"next\":{}}}", (next || offset < self.have) as u8, self.have);
        want_ack || offset > self.have || self.have == self.size
    }
    pub fn commit(&mut self, out: &mut String<160>) -> Option<(u32, u32)> {
        let good = !lent() && self.all().is_some_and(|staged| right(staged, self.crc32));
        let _ = write!(out, "{{\"ok\":{},\"flashing\":{}}}", good as u8, good as u8);
        good.then_some((self.size, self.crc32))
    }
}

pub fn write(size: u32, crc32: u32) -> ! {
    unsafe { commit_and_reboot(core::ptr::addr_of!(STAGED) as *const u8, size, crc32) }
}
