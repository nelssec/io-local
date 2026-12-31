//! The recovery program: it can be reached by radio, keeps the batteries charged, and puts io-local or
//! stock back. Linked twice, for copy A and copy B.
//!
//! It has only ever run in the emulator (`tools/test_program.py`). It must not go on a pair before
//! `io-local-boot` knows who is running (see the handover note `recovery-build.md`).
#![no_std]

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use embassy_executor::raw::Executor;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Timer};
use recovery_choice::{Copy, NEW_SWITCHER_ON_TRIAL, Request, allowed, place};

#[cfg(feature = "charger")]
mod charger;
#[cfg(feature = "nand")]
mod nand;
#[cfg(feature = "radio")]
mod radio;
#[cfg(feature = "replace")]
mod replace;
#[cfg(feature = "restore")]
mod restore;
#[cfg(feature = "update")]
mod update;

/// The approval for the maker's program area, in the owner's words with a date. Set when building
/// (`RECOVERY_RESTORE_APPROVAL`), empty until the owner gives one: then stock is not written back by us.
#[cfg(feature = "restore")]
const APPROVED: &str = match option_env!("RECOVERY_RESTORE_APPROVAL") {
    Some(words) => words,
    None => "",
};

/// The same for copy B's place, which lies in that area too (`RECOVERY_COPY_B_APPROVAL`): without it copy A
/// does not write copy B.
#[cfg(feature = "replace")]
const COPY_B_APPROVED: &str = match option_env!("RECOVERY_COPY_B_APPROVAL") {
    Some(words) => words,
    None => "",
};

/// One sector on its way to the flash. Only [`jobs`] uses it, for one job at a time.
#[cfg(any(feature = "restore", feature = "replace"))]
static mut SECTOR: [u8; 8192] = [0; 8192];

/// Longest message: 5 bytes of head, 200 of a NAND page.
/// As long as the radio passes one on.
type Message = heapless::Vec<u8, 512>;

static mut EXECUTOR: core::mem::MaybeUninit<Executor> = core::mem::MaybeUninit::uninit();
/// A phone has been connected in this start.
static PROVEN: AtomicBool = AtomicBool::new(false);
/// Stock is being written: no radio meanwhile.
static BUSY: AtomicBool = AtomicBool::new(false);
static MESSAGES: Channel<CriticalSectionRawMutex, Message, 4> = Channel::new();
static ANSWERS: Channel<CriticalSectionRawMutex, Answer, 8> = Channel::new();
/// The last answer, for a look from outside.
#[unsafe(no_mangle)]
static RECOVERY_SAID: AtomicU32 = AtomicU32::new(u32::MAX);

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
#[allow(dead_code)]
enum Answer {
    No = 0,
    Done = 1,
    /// Too many messages at once: send it again.
    Full = 2,
    /// Not on the charger, or less than half full.
    Battery = 3,
    /// Stock's image for the second core is not in its place.
    SecondCore = 4,
    /// The owner has not approved this write.
    NotApproved = 5,
    /// The package on the NAND is not right.
    Package = 6,
    /// What was sent is not a whole recovery made for the other copy's place, or not the one asked for.
    Image = 7,
    /// The flash does not take what is written to it. The other copy is not whole now: send it again.
    Broken = 8,
}

impl From<bool> for Answer {
    fn from(done: bool) -> Self {
        if done { Self::Done } else { Self::No }
    }
}

#[unsafe(no_mangle)]
extern "C" fn io_local_main() -> ! {
    #[cfg(feature = "charger")]
    charger::first();
    BUSY.store(restoring(), Relaxed);
    unsafe {
        let executor: &'static Executor = (*core::ptr::addr_of_mut!(EXECUTOR)).write(Executor::new(usize::MAX as *mut ()));
        let spawner = executor.spawner();
        spawner.spawn(watchdog().unwrap());
        spawner.spawn(jobs().unwrap());
        #[cfg(feature = "charger")]
        spawner.spawn(charger::task().unwrap());
        #[cfg(feature = "radio")]
        spawner.spawn(radio::task().unwrap());
        loop {
            executor.poll();
            cortex_m::asm::wfe();
        }
    }
}

/// Copy A was writing stock back when it last stopped.
fn restoring() -> bool {
    cfg!(feature = "restore") && recovery_chip::running_copy() == Copy::A && recovery_choice::restoring(&NOW)
}

const NOW: recovery_chip::Now = recovery_chip::Now { writing_fails: false };

/// Every change of the flash goes through here: the controller is locked otherwise.
fn flash<R>(change: impl FnOnce() -> R) -> R {
    io_local_boot::mpu::with_nor_ctrl_writable(change)
}

#[cfg(any(feature = "nand", feature = "replace"))]
fn alive() {
    io_local_boot::watchdog_feed();
    #[cfg(feature = "charger")]
    charger::poke();
}

/// The watchdog, and this copy's failed starts forgotten once it is proven.
#[embassy_executor::task]
async fn watchdog() {
    let mut forgotten = false;
    loop {
        io_local_boot::watchdog_feed();
        if PROVEN.load(Relaxed) && !forgotten {
            forgotten = flash(|| recovery_chip::forget(recovery_chip::running_copy().starts_at()));
            if NEW_SWITCHER_ON_TRIAL {
                forgotten &= flash(recovery_chip::confirm_switch);
            }
        }
        Timer::after(Duration::from_millis(500)).await;
    }
}

/// Called by the radio, from any task: a phone is there.
#[unsafe(no_mangle)]
#[inline(never)]
extern "C" fn recovery_reached() {
    PROVEN.store(true, Relaxed);
}

/// Called by the radio: a message from the phone. It is carried out by [`jobs`], and answered there.
///
/// # Safety
/// `length` bytes at `data` can be read.
#[unsafe(no_mangle)]
#[inline(never)]
unsafe extern "C" fn recovery_message(data: *const u8, length: usize) {
    let Ok(message) = Message::from_slice(unsafe { core::slice::from_raw_parts(data, length) }) else {
        return say(Answer::No);
    };
    if MESSAGES.try_send(message).is_err() {
        say(Answer::Full);
    }
}

fn say(answer: Answer) {
    RECOVERY_SAID.store(answer as u32, Relaxed);
    let _ = ANSWERS.try_send(answer);
}

/// One thing at a time, in the order asked.
#[embassy_executor::task]
async fn jobs() {
    #[cfg(feature = "restore")]
    if BUSY.load(Relaxed) {
        restore::go_on().await;
        BUSY.store(false, Relaxed);
    }
    loop {
        let message = MESSAGES.receive().await;
        say(message_is(&message).await);
    }
}

/// `[what, u32, bytes]`: 1 open the NAND for writing, 2 erase a block, 3 bytes of a page, 4 write the page,
/// 5 check the package, 6 the same and let the maker's updater install it, 7 the same and write it back
/// ourselves, 8 start io-local again, 9 write what was sent over the other recovery copy (the number is its
/// CRC-32), 10 start the other copy, once.
async fn message_is(data: &[u8]) -> Answer {
    let Some((&what, rest)) = data.split_first() else { return Answer::No };
    let Some((number, bytes)) = rest.split_first_chunk::<4>() else { return Answer::No };
    let _ = (u32::from_le_bytes(*number), bytes);
    match what {
        #[cfg(feature = "nand")]
        1..=5 => nand::message(what, u32::from_le_bytes(*number), bytes).await,
        #[cfg(feature = "restore")]
        6 => restore::by_the_updater(),
        #[cfg(feature = "restore")]
        7 => restore::begin(),
        8 => asked(Request::StartIoLocal),
        #[cfg(feature = "replace")]
        9 => replace::the_other(u32::from_le_bytes(*number)).await,
        10 => asked(Request::StartOther),
        _ => Answer::No,
    }
}

/// Do what was asked if the rules allow it. Does not come back when it worked.
fn asked(request: Request) -> Answer {
    let running = recovery_chip::running_copy();
    if !allowed(&mut { NOW }, running, PROVEN.load(Relaxed), request) {
        return Answer::No;
    }
    let done = flash(|| match request {
        Request::StartIoLocal => {
            // A restore that was begun is given up with this, or it would go on at some later start.
            (!recovery_choice::restoring(&NOW) || recovery_chip::restoring_is_over()) && recovery_chip::forget(place::IO_LOCAL_TRIES)
        }
        Request::BackToStock => recovery_chip::give_up_program_area(),
        Request::StartOther => recovery_chip::give_turn(running.other()),
        Request::WriteStock | Request::Replace(_) => false,
    });
    if done {
        io_local_boot::soc_reset(false)
    }
    Answer::No
}
