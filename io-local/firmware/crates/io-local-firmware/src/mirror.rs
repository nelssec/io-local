//! The mirror: while Lens has switched it on, a copy of what the left eye is shown goes to the
//! phone. What is sent and when it ends is `io_local_protocol::mirror`'s; this file gives it the
//! display's picture and the link.
//!
//! Off, as at every start, all of this is a task waiting for a signal, with no timer, and one
//! look at [`ON`] in each round of the display's loop.
//!
//! The picture is read where the display's code left it, after the frame has gone to the panels
//! or while nothing is drawn, so nothing is copied and no frame waits for one that is being
//! made here. On the link the pieces go by the bulk queue, a few at a time, and only while the
//! microphone's sound has nothing to send.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use embassy_futures::select::select;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use io_local_bt::bulk;
use io_local_bt::rnlink::Business;
use io_local_display::{Gray4Canvas, MARGIN_LEFT_BYTES, STRIDE};
use io_local_hal::log_println;
use io_local_protocol::mirror::{Around, Ask, Frame, Mirror, Picture, Why, may_send};

use crate::events::{FAST_OTA_ACTIVE, OsEvent, SCREEN_ACTIVE_ATOMIC, TEMPLE_OPEN_ATOMIC, post_os_event, snapshot_diag};

/// The most time one frame may take to make, about: the display's loop waits for it.
const MAKE_US: u32 = 3_000;
const SAY_EVERY_MS: u32 = 10_000;

struct Shared(UnsafeCell<Mirror>);
// SAFETY: one core, and tasks that take turns: `with` never holds it over an await, and nothing
// here is reached from an interrupt.
unsafe impl Sync for Shared {}

static MIRROR: Shared = Shared(UnsafeCell::new(Mirror::new()));
static ON: AtomicBool = AtomicBool::new(false);
static WORK: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// For the log: the longest making a frame took, and rounds the sound went first.
static LONGEST_US: AtomicU32 = AtomicU32::new(0);
static SOUND_FIRST: AtomicU32 = AtomicU32::new(0);

fn with<R>(work: impl FnOnce(&mut Mirror) -> R) -> R {
    // SAFETY: see `Shared`; no caller calls another from inside.
    work(unsafe { &mut *MIRROR.0.get() })
}

/// The mirror, and the room for the frame on its way: a part of the update staging buffer that
/// nothing else uses while no update is received ([`crate::mic_live`] says who has what of it).
/// `None` while one is, which also ends the mirror: see [`give_up_buffer`].
fn with_frame<R>(work: impl FnOnce(&mut Mirror, &mut Frame) -> R) -> Option<R> {
    if FAST_OTA_ACTIVE.load(Relaxed) {
        return None;
    }
    // SAFETY: `FRAME_AT` keeps clear of the microphone's parts and lies within the buffer. An
    // update's pieces are written by the Bluetooth task, never in the middle of this, and only
    // while the flag is set. Any bytes make a `Frame`.
    let frame = unsafe { &mut *crate::staging().0.add(crate::mic_live::FRAME_AT).cast::<Frame>() };
    Some(with(|mirror| work(mirror, frame)))
}

/// An update is about to use the staging buffer: the frame on its way is gone, and the mirror ends
/// here, so that none is sent of which a part is the update's.
pub fn give_up_buffer() {
    if on() {
        end(Why::Update);
    }
}

fn now_ms() -> u32 {
    io_local_hal::time::now_ms() as u32
}

pub fn on() -> bool {
    ON.load(Relaxed)
}

fn around() -> Around {
    Around {
        ms: now_ms(),
        settled: io_local_hal::time::now_ms() >= crate::mic_capture::CHANGE_AFTER_MS,
        link: bulk::link_ready().then(bulk::epoch),
        update: FAST_OTA_ACTIVE.load(Relaxed),
        folded: !TEMPLE_OPEN_ATOMIC.load(Relaxed),
        battery: snapshot_diag().min_battery_pct(),
        heat: crate::battery_care::microphone_off(),
        dark: !SCREEN_ACTIVE_ATOMIC.load(Relaxed),
    }
}

fn tell(why: Option<Why>) -> bool {
    let state = with(|mirror| mirror.state(now_ms(), why));
    bulk::try_send(Business::NativeAppData, &state).is_ok()
}

/// A payload of the application channel that is for the mirror. True if it was.
pub fn message(payload: &[u8]) -> bool {
    if !payload.starts_with(&io_local_protocol::mirror::HEAD) {
        return false;
    }
    let around = around();
    let was_on = on();
    match Ask::read(payload) {
        Some(Ask::Start { minutes, fps }) => match with(|mirror| mirror.start(minutes, fps, &around)) {
            Ok(()) => {
                ON.store(true, Relaxed);
                log_println!("[MIRROR] on for {} min, {} frames a second at most", minutes, fps);
                tell(None);
                WORK.signal(());
            }
            Err(why) => {
                log_println!("[MIRROR] refused: {}", why as u8);
                end(why);
            }
        },
        Some(Ask::Stop) => end(Why::Asked),
        Some(ask) if was_on => with(|mirror| {
            mirror.heard(around.ms);
            if ask == Ask::Key {
                mirror.key();
            }
        }),
        _ => {}
    }
    if on() != was_on {
        // The mark comes or goes now.
        post_os_event(OsEvent::TimerTick);
    }
    true
}

/// The log has the reason's number (`Why`); Lens has the words.
fn end(why: Why) {
    with(Mirror::stop);
    if ON.swap(false, Relaxed) {
        log_println!("[MIRROR] off: {}", why as u8);
        post_os_event(OsEvent::TimerTick);
        WORK.signal(());
    }
    tell(Some(why));
}

/// From the display's loop with nothing being drawn: `fb` holds the picture an eye is shown, or
/// is about to be, moved `down` for that eye (undone here); `drew`: it is a new one. The time this took, in microseconds.
pub fn offer(fb: &Gray4Canvas, down: i8, drew: bool) -> u32 {
    if !on() {
        return 0;
    }
    let from = crate::clock_us_low();
    let took = || crate::clock_us_low().wrapping_sub(from);
    let made = with_frame(|mirror, frame| {
        if drew {
            mirror.drew();
        }
        let picture = Picture { bytes: fb.as_bytes(), first: MARGIN_LEFT_BYTES, stride: STRIDE, down };
        mirror.make(frame, now_ms(), picture, || took() >= MAKE_US)
    })
    .unwrap_or(false);
    let us = took();
    if made {
        LONGEST_US.fetch_max(us, Relaxed);
        WORK.signal(());
    }
    us
}

/// How long the display's loop may sleep, if the mirror wants the picture before that.
pub fn look_in_ms() -> Option<u32> {
    on().then(|| with(|mirror| mirror.due_in_ms(now_ms())))
}

/// Hands pieces to the link while it has room and the sound has nothing to send. True if some
/// are left.
fn send_pieces() -> bool {
    let mut piece = [0u8; bulk::FRAME_MAX];
    let room = bulk::max_payload().min(bulk::FRAME_MAX);
    loop {
        let len = with_frame(|mirror, frame| mirror.piece(frame, &mut piece[..room])).unwrap_or(0);
        if len == 0 {
            return false;
        }
        let sound = crate::mic_live::owes();
        SOUND_FIRST.fetch_add(sound as u32, Relaxed);
        if !may_send(bulk::free_slots(), sound) || bulk::try_send(Business::NativeAppData, &piece[..len]).is_err() {
            return true;
        }
        with(|mirror| mirror.sent(len));
    }
}

#[embassy_executor::task]
pub async fn task() {
    loop {
        WORK.wait().await;
        let mut said_ms = now_ms();
        while on() {
            let around = around();
            match with(|mirror| mirror.look(&around)) {
                Ok(true) => {
                    tell(None);
                }
                Ok(false) => {}
                Err(why) => {
                    end(why);
                    break;
                }
            }
            let left = send_pieces();
            let window = around.ms.wrapping_sub(said_ms);
            if window >= SAY_EVERY_MS {
                said_ms = around.ms;
                let count = with(|mirror| core::mem::take(&mut mirror.count));
                log_println!(
                    "[MIRROR] {} B/s, {} frames in {} ms, {} pictures passed over; making one took {} us at most; the sound went first {} times",
                    count.bytes * 1_000 / window,
                    count.frames,
                    window,
                    count.passed,
                    LONGEST_US.swap(0, Relaxed),
                    SOUND_FIRST.swap(0, Relaxed)
                );
            }
            let _ = select(WORK.wait(), Timer::after(Duration::from_millis(if left { 5 } else { 250 }))).await;
        }
    }
}
