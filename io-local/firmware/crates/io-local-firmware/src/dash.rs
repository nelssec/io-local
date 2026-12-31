//! Dashboards made in Lens: the glasses' side of sending, looking at, storing and choosing them.
//!
//! The rules are `io_local_layout::link::Desk`'s, the store is `io_local_storage::dash_log`'s
//! (blocks 996 to 999 of the storage chip) and the drawing is the dashboard app's (`made`).
//! This file joins them: messages come in from the Bluetooth task, a task of its own works on
//! the chip one page at a time, and the display's loop keeps the shell's settings in step.
//!
//! The chip is reached only through `audio_store::dash_access`: nothing is written in the first
//! 75 seconds, while an update is running, or before the area has been taken from stock. Whether
//! sound is kept does not matter.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use io_local_app_dashboard::made;
use io_local_app_sdk::SystemSnapshot;
use io_local_hal::log_println;
use io_local_layout::link::{Desk, LIST, Show, Turn};
use io_local_pac::{mem, read32, write32};
use io_local_protocol::notify::NotifyMessage;
use io_local_storage::dash_log::{DashLog, Shelf};
use io_local_storage::saved_log::key;

use crate::events::{BleOutbound, OsEvent, post_ble_outbound, post_os_event};

/// One word of retained RAM (`kept.rs` lists who has which): this word while one eye's picture of a
/// made dashboard is put together. A start that finds it was a restart in the middle of that.
const DRAWING: u32 = mem::BOOT_RECORD_ADDR + 0x1840;
const DRAWING_NOW: u32 = 0x4453_4844; // "DHSD"

struct Shared<T>(UnsafeCell<T>);
// SAFETY: one core, and tasks that take turns: `with` never holds it over an await, and nothing
// here is reached from an interrupt.
unsafe impl<T> Sync for Shared<T> {}

static DESK: Shared<Desk> = Shared(UnsafeCell::new(Desk::new()));
/// Made when it is first looked for (`FOUND`), as it would otherwise take its room in the flash too.
static LOG: Shared<MaybeUninit<DashLog>> = Shared(UnsafeCell::new(MaybeUninit::uninit()));
static FOUND: AtomicBool = AtomicBool::new(false);
static WORK: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// What the shell's settings last said is home: another number there is the wearer's choice.
static SEEN: AtomicU8 = AtomicU8::new(0);
/// The shell's settings are to be brought in step.
static MOVED: AtomicBool = AtomicBool::new(true);

fn with<R>(work: impl FnOnce(&mut Desk) -> R) -> R {
    // SAFETY: see `Shared`; no caller calls another from inside.
    work(unsafe { &mut *DESK.0.get() })
}

fn now_ms() -> u32 {
    io_local_hal::time::now_ms() as u32
}

/// The desk with the store in reach.
fn with_shelf<R>(writing: bool, work: impl FnOnce(&mut Desk, &mut Shelf<'_>) -> R) -> Result<R, &'static str> {
    with_store(writing, |shelf| with(|desk| work(desk, shelf)))
}

/// The store, for the dashboards and for the teleprompter's scripts, which lie in it too
/// (`prompter.rs`). It is looked for the first time.
pub fn with_store<R>(writing: bool, work: impl FnOnce(&mut Shelf<'_>) -> R) -> Result<R, &'static str> {
    let (mut work, mut done) = (Some(work), None);
    reach_store(writing, &mut |shelf| done = work.take().map(|work| work(shelf)))?;
    done.ok_or("the store was not looked at")
}

/// One copy of this in the firmware, not one for each use of [`with_store`].
fn reach_store(writing: bool, work: &mut dyn FnMut(&mut Shelf<'_>)) -> Result<(), &'static str> {
    if crate::FAST_OTA_ACTIVE.load(Relaxed) {
        return Err("an update is running");
    }
    crate::audio_store::dash_access(writing, |chip, reserve, scratch| {
        // SAFETY: `dash_access` lets one caller in at a time.
        let log = unsafe { &mut *LOG.0.get() };
        let log = if FOUND.swap(true, Relaxed) {
            // SAFETY: written by the first to come here.
            unsafe { log.assume_init_mut() }
        } else {
            let log = log.write(DashLog::new());
            log.mount(chip, reserve);
            log
        };
        work(&mut Shelf { log, chip, reserve, scratch })
    })
}

/// Does what the desk says is to be done, in its order.
fn act(turn: Turn) {
    if let Some(choice) = turn.save {
        // On the chip before it is drawn, if it may be written now. If not it waits, and a
        // start before then finds the choice before this one.
        let _ = crate::saved::save_now(key::DASHBOARD, &choice);
    }
    let shown = match turn.show {
        Show::AsItIs => Ok(()),
        Show::Preview(page) => {
            post_os_event(OsEvent::ShowHome { begins: !made::previewing() });
            with(|desk| made::preview(Some(desk.held()), page))
        }
        Show::PreviewOver => made::preview(None, 0),
        Show::Chosen => with(|desk| made::choose(Some(desk.held()))),
        Show::BuiltIn => {
            let _ = made::preview(None, 0);
            made::choose(None)
        }
    };
    if let Err(refused) = shown {
        log_println!("[DASH] not shown: {}", refused.why.words());
    }
    if turn.show != Show::AsItIs {
        // The display's loop looks again now, not at its next round.
        post_os_event(OsEvent::TimerTick);
    }
    if let Some(say) = turn.say {
        log_println!("[DASH] {}", say.words());
        post_os_event(OsEvent::NotifyMsg(NotifyMessage::Toast(io_local_shell::own_card_toast("Dashboard", say.words(), 8_000))));
    }
    if turn != Turn::default() {
        MOVED.store(true, Relaxed);
    }
    if turn.tell {
        tell();
    }
    if with(|desk| desk.waits()) {
        WORK.signal(());
    }
}

fn tell() {
    for part in 0..2 {
        post_ble_outbound(BleOutbound::Dashboards { part });
    }
}

/// How things stand, for a message to the phone: made when it is sent, so it is never old.
pub fn state(part: u8) -> [u8; io_local_layout::link::MAX_REPLY] {
    with(|desk| desk.state(part))
}

/// At the start, after the saved settings and before the first frame: the chosen dashboard.
pub fn start() {
    // SAFETY: one word of retained RAM kept for this.
    let hung = unsafe { read32(DRAWING) } == DRAWING_NOW;
    drawn();
    let mut saved = [0u8; 2];
    if crate::saved::get_bytes(key::DASHBOARD, &mut saved) != Some(2) {
        saved = [0; 2];
    }
    match with_shelf(false, |desk, shelf| {
        let turn = desk.start(shelf, saved, hung);
        (turn, desk.work(shelf).unwrap_or_default())
    }) {
        Ok((first, second)) => {
            act(first);
            act(second);
        }
        Err(why) => log_println!("[DASH] the store cannot be read: {}; the built-in dashboard is shown", why),
    }
    let (home, state) = with(|desk| (desk.home(), desk.state(0)));
    log_println!("[DASH] home {} (saved {}, {}), slots 0x{:02x}{}", home, saved[0], saved[1], state[9], if hung { ", the last run ended while it was drawn" } else { "" });
}

/// A payload of the application channel that is for the desk. True if it was.
pub fn message(payload: &[u8]) -> bool {
    if !payload.starts_with(&io_local_layout::link::HEAD) {
        return false;
    }
    if let [_, _, LIST, part, ..] = *payload {
        post_ble_outbound(BleOutbound::Dashboards { part: part.min(1) });
        return true;
    }
    let (answer, turn) = with(|desk| desk.take(payload, now_ms()));
    if let Some(answer) = answer {
        if let Some(refused) = answer.why {
            log_println!("[DASH] refused: {} (widget {:?})", refused.why.words(), refused.widget);
        }
        post_ble_outbound(BleOutbound::DashboardAnswer(answer));
    }
    act(turn);
    true
}

pub fn link_lost() {
    act(with(|desk| desk.link_lost()));
}

/// The crown is held while the temples open.
pub fn crown_held() {
    act(with(|desk| desk.built_in_for_now()));
}

/// Each round of the display's loop: what the wearer chose in the settings, what is over by
/// now, and the settings kept in step. Two compares when nothing has changed.
pub fn watch(sys: &mut SystemSnapshot) {
    if sys.dashboard != SEEN.load(Relaxed) {
        // Busy, or gone: the settings go back to what is.
        act(with(|desk| desk.choose(sys.dashboard)).unwrap_or_default());
        MOVED.store(true, Relaxed);
    }
    let turn = with(|desk| desk.tick(now_ms()));
    if turn != Turn::default() {
        act(turn);
    }
    if MOVED.swap(false, Relaxed) {
        with(|desk| {
            sys.dashboard = desk.home();
            sys.dashboards = desk.state(0)[9];
            sys.dashboard_name.clear();
            let _ = sys.dashboard_name.push_str(desk.info(desk.home()).map_or("", |info| info.name()));
        });
        SEEN.store(sys.dashboard, Relaxed);
    }
}

/// How long the display's loop may sleep, if the desk has something to do before that.
pub fn look_in_ms() -> Option<u32> {
    with(|desk| desk.look_in_ms(now_ms()))
}

/// Around putting one eye's picture together: a restart in the middle of it is remembered, against
/// the stored dashboard. A preview is gone with the restart, and is nothing to hold against that.
pub fn drawing() {
    if made::shown() && !made::previewing() {
        // SAFETY: one word of retained RAM kept for this.
        unsafe { write32(DRAWING, DRAWING_NOW) };
    }
}

pub fn drawn() {
    // SAFETY: as above.
    unsafe {
        if read32(DRAWING) == DRAWING_NOW {
            write32(DRAWING, 0);
        }
    }
}

/// A frame was shown; `layout_us`: putting one eye's picture together. True if it was of a
/// made dashboard.
pub fn frame(layout_us: u32) -> bool {
    let made = made::drew();
    if made {
        let turn = with(|desk| desk.drew(layout_us / 1_000, now_ms()));
        if turn != Turn::default() {
            log_println!("[DASH] too slow: {} us for one eye", layout_us);
            act(turn);
        }
    }
    made
}

/// The store could not be reached: when to try again, if that is only for now.
pub fn again_in_ms(why: &'static str) -> Option<u64> {
    if why == crate::audio_store::IN_USE {
        Some(20)
    } else if io_local_hal::time::now_ms() < 80_000 || io_local_bt::bulk::paused() || crate::FAST_OTA_ACTIVE.load(Relaxed) {
        Some(1_000)
    } else {
        None
    }
}

/// The task that stores and fetches. It sleeps until there is something to.
#[embassy_executor::task]
pub async fn task() {
    loop {
        WORK.wait().await;
        while with(|desk| desk.waits()) {
            // Fetching only reads, and may be done at any time.
            let writing = with(|desk| desk.writes());
            match with_shelf(writing, |desk, shelf| {
                let turn = desk.work(shelf);
                if writing && !desk.waits() && desk.failed() {
                    log_println!("[DASH] not stored: blocks 996 to 999 did not take it, or hold sound the phone has not taken");
                }
                turn
            }) {
                Ok(Ok(turn)) => {
                    act(turn);
                    // One page a turn: everything else runs in between.
                    Timer::after(Duration::from_millis(5)).await;
                }
                Ok(Err(())) => Timer::after(Duration::from_millis(1_000)).await,
                Err(why) => match again_in_ms(why) {
                    Some(ms) => Timer::after(Duration::from_millis(ms)).await,
                    None => {
                        log_println!("[DASH] not stored: {}", why);
                        act(with(|desk| desk.cannot()));
                    }
                },
            }
        }
    }
}
