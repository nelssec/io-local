//! The teleprompter's scripts: the glasses' side of taking them from the phone and keeping them.
//!
//! The rules are `io_local_app_prompter::desk`'s, and the store is the one the dashboards are in
//! (`dash::with_store`: blocks 996 to 999, and nothing written in the first 75 seconds or while an
//! update is running). Messages come in from the Bluetooth task, a task of its own writes one page
//! at a time, and the display's loop hands the page what it has asked for.

use core::cell::UnsafeCell;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use io_local_app_prompter::PrompterApp;
use io_local_app_prompter::desk::{Answer, Desk, HEAD, LIST, MAX_REPLY};
use io_local_hal::log_println;

use crate::dash::{again_in_ms, with_store};
use crate::events::{BleOutbound, OsEvent, post_ble_outbound, post_os_event};

struct Shared(UnsafeCell<Desk>);
// SAFETY: one core, and tasks that take turns: `with` never holds it over an await, and nothing
// here is reached from an interrupt.
unsafe impl Sync for Shared {}

static DESK: Shared = Shared(UnsafeCell::new(Desk::new()));
static WORK: Signal<CriticalSectionRawMutex, ()> = Signal::new();

fn with<R>(work: impl FnOnce(&mut Desk) -> R) -> R {
    // SAFETY: see `Shared`; no caller calls another from inside.
    work(unsafe { &mut *DESK.0.get() })
}

/// Which scripts there are. Asked again by the first message, should the store not be in reach yet.
pub fn start() {
    if let Err(why) = with_store(false, |shelf| with(|desk| desk.start(shelf))) {
        log_println!("[PROMPT] the scripts cannot be read: {}", why);
    }
}

pub fn state(part: u8) -> [u8; MAX_REPLY] {
    with(|desk| desk.state(part))
}

/// A payload of the application channel that is for the desk. True if it was.
pub fn message(payload: &[u8]) -> bool {
    if !payload.starts_with(&HEAD) {
        return false;
    }
    if !with(|desk| desk.known()) {
        start();
    }
    if let [_, _, LIST, part, ..] = *payload {
        post_ble_outbound(BleOutbound::PrompterScripts { part });
        return true;
    }
    let Ok(answer) = with(|desk| desk.take(payload)) else { return false };
    say(answer);
    if with(|desk| desk.waits()) {
        WORK.signal(());
    }
    true
}

fn say(answer: Option<Answer>) {
    if let Some(answer) = answer {
        log_println!("[PROMPT] op {} of {}: {:?}, next {}", answer.op, answer.slot, answer.result, answer.next);
        post_ble_outbound(BleOutbound::PrompterAnswer(answer));
    }
}

/// Each round of the display's loop: the list if it is another, and a page of the script being opened.
pub fn watch(app: &mut PrompterApp) {
    // The store was not in reach at the start: once more when the page is opened, phone or no phone.
    if app.in_front() && !with(|desk| desk.known()) {
        start();
    }
    with(|desk| app.look(desk));
    if let Some(place) = app.farewell() {
        post_ble_outbound(BleOutbound::PrompterWhere(place));
    }
    if with(|desk| desk.waits()) {
        WORK.signal(());
    }
    if app.loads() {
        // In use, or an update is running: the next round.
        let _ = with_store(false, |shelf| with(|desk| app.load(desk, shelf)));
    }
}

/// The task that stores. It sleeps until there is something to.
#[embassy_executor::task]
pub async fn task() {
    loop {
        WORK.wait().await;
        while with(|desk| desk.waits()) {
            match with_store(true, |shelf| with(|desk| desk.work(shelf))) {
                Ok(Ok(answer)) => {
                    if answer.is_some() {
                        // The list may be another: the display's loop looks.
                        post_os_event(OsEvent::TimerTick);
                    }
                    say(answer);
                    Timer::after(Duration::from_millis(5)).await;
                }
                Ok(Err(())) => Timer::after(Duration::from_millis(1_000)).await,
                Err(why) => match again_in_ms(why) {
                    Some(ms) => Timer::after(Duration::from_millis(ms)).await,
                    None => {
                        log_println!("[PROMPT] not stored: {}", why);
                        say(with(|desk| desk.cannot()));
                    }
                },
            }
        }
    }
}
