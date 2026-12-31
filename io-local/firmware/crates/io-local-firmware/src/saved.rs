//! Settings that are still there after a restart.
//!
//! They are kept in the last four blocks (1000 to 1003) of the storage chip's sound area, by
//! `io_local_storage::saved_log`: see there for how, and for the list of keys. This file is the
//! glasses' side: when the chip may be written, the waiting, and the settings that are saved.
//!
//! Setting a value here only notes it in memory. A task of its own writes what has changed,
//! three seconds after the last change, one page at a time with the other tasks running in
//! between, and writes nothing if the chip already holds that value. It sleeps until something
//! changes: it has no timer otherwise.
//!
//! The chip is reached only through `audio_store::saved_access`, so one thing at a time uses
//! it, and nothing is written in the first 75 seconds after a start, while an update is
//! running, or before the area has been taken from stock (until then it is stock's
//! filesystem, and writing into it would spoil that). Lens has it taken once the wearer agrees, for sound
//! or for dashboards and settings alone; once the store has a block of its own it goes on saving even
//! if sound-keeping is later switched off. What could not be written
//! waits and is tried again. Nothing personal is kept here, and not the trial switches (deeper
//! sleep, the radio ones): those start off.

// Not every width of value has a setting yet.
#![allow(dead_code)]

use core::cell::{Cell, RefCell, UnsafeCell};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use io_local_app_sdk::SystemSnapshot;
use io_local_hal::log_println;
use io_local_protocol::alerts::AlertRules;
use io_local_protocol::system::EyeFit;
use io_local_sensors::held;
use io_local_storage::saved_log::{MAX_VALUE, Put, SaveError, SavedLog, Status, Why, key};

/// How long after the last change before it is written: a switch flicked back and forth, or a
/// fit that is still settling, is one write.
const WRITE_AFTER_MS: u64 = 3_000;
/// How long before trying again when the chip may not be written yet (just started, an update).
const AGAIN_SOON_MS: u64 = 5_000;
/// And when it may not be for some other reason (no store, sound not kept on the glasses).
const AGAIN_LATER_MS: u64 = 600_000;

/// Values waiting to be written. More than this many different keys at once are not expected
/// (there are twenty-four places); one more would be refused and said.
const WAITING: usize = 24;

#[derive(Clone, Copy)]
struct Waiting {
    /// 0: free.
    key: u16,
    len: u8,
    value: [u8; MAX_VALUE],
}

struct Store(UnsafeCell<SavedLog>);
// SAFETY: only reached inside `audio_store::saved_access`, which lets one caller in at a time.
unsafe impl Sync for Store {}

static STORE: Store = Store(UnsafeCell::new(SavedLog::new()));
/// 0 not looked for yet, 1 looked for.
static FOUND: AtomicU8 = AtomicU8::new(0);
static WAITS: Mutex<CriticalSectionRawMutex, RefCell<[Waiting; WAITING]>> =
    Mutex::new(RefCell::new([Waiting { key: 0, len: 0, value: [0; MAX_VALUE] }; WAITING]));
static CHANGED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
/// The switches as last seen in the shell, a bit each: see [`switches`].
static SWITCHES: AtomicU8 = AtomicU8::new(0);
/// The crown's level as last seen in the shell.
static CROWN: AtomicU8 = AtomicU8::new(1);
/// The rules for alerts as last seen in the shell.
static ALERTS: Mutex<CriticalSectionRawMutex, Cell<AlertRules>> = Mutex::new(Cell::new(AlertRules::DEFAULT));
static SAID_REFUSED: AtomicBool = AtomicBool::new(false);

fn say_status(status: Status) {
    match status.unavailable {
        None => match status.block {
            Some(block) => log_println!("[SAVE] store ok: block {}, {} records, {}% used", block, status.records, status.used_pct),
            None => log_println!("[SAVE] store ok: block none yet, 0 records, 0% used (made at the first write)"),
        },
        Some(Why::TooFewBlocks { good }) => {
            log_println!("[SAVE] store unavailable: {} of its 4 blocks can be used and it needs 2; settings start at their defaults", good)
        }
        Some(Why::OldSound { held }) => log_println!(
            "[SAVE] store unavailable for now: {} of its 4 blocks still hold sound the phone has not taken; settings start at their defaults",
            held
        ),
    }
}

/// The store, found if it has not been. `writing`: see `audio_store::saved_access`.
fn with_store<R>(
    writing: bool,
    work: impl FnOnce(&mut SavedLog, &mut dyn io_local_storage::audio_log::AudioChip, io_local_storage::saved_log::Reserve, &mut [u8; 2048]) -> R,
) -> Result<R, &'static str> {
    if crate::FAST_OTA_ACTIVE.load(Relaxed) {
        return Err("an update is running");
    }
    crate::audio_store::saved_access(writing, |chip, reserve, page| {
        // SAFETY: see `Store`.
        let store = unsafe { &mut *STORE.0.get() };
        // Looked for at the first call, and again whenever there was none and something is to
        // be written: the audio log may have let go of a block since.
        if FOUND.load(Relaxed) == 0 || (writing && !store.available()) {
            let was = FOUND.swap(1, Relaxed);
            let status = store.mount(chip, reserve);
            if was == 0 || status.unavailable.is_none() {
                say_status(status);
            }
        }
        work(store, chip, reserve, page)
    })
}

/// Looks for the store and says how it stands. Called once, at the start; reads only.
pub fn start() {
    if let Err(why) = with_store(false, |_, _, _, _| ()) {
        log_println!("[SAVE] store unavailable: {}; settings start at their defaults", why);
    }
}

/// The value of `key` into `out`: its length, or `None` if nothing is saved (or cannot be read).
pub fn get_bytes(key: u16, out: &mut [u8]) -> Option<usize> {
    // What is waiting to be written is the newest.
    let waiting = WAITS.lock(|waits| {
        let waits = waits.borrow();
        let found = waits.iter().find(|wait| wait.key == key)?;
        let len = found.len as usize;
        (len <= out.len()).then(|| {
            out[..len].copy_from_slice(&found.value[..len]);
            len
        })
    });
    if waiting.is_some() {
        return waiting;
    }
    with_store(false, |store, chip, _, _| store.get(chip, key, out)).ok().flatten()
}

pub fn get_bool(key: u16, default: bool) -> bool {
    get_u8(key, default as u8) != 0
}

pub fn get_u8(key: u16, default: u8) -> u8 {
    let mut out = [0u8; 1];
    if get_bytes(key, &mut out) == Some(1) { out[0] } else { default }
}

pub fn get_i16(key: u16, default: i16) -> i16 {
    let mut out = [0u8; 2];
    if get_bytes(key, &mut out) == Some(2) { i16::from_le_bytes(out) } else { default }
}

/// Notes a value to be saved (64 bytes at most). The chip is not touched here.
pub fn set_bytes(key: u16, value: &[u8]) {
    if key == 0 || value.len() > MAX_VALUE {
        return;
    }
    let noted = WAITS.lock(|waits| {
        let mut waits = waits.borrow_mut();
        let at = waits.iter().position(|wait| wait.key == key).or_else(|| waits.iter().position(|wait| wait.key == 0))?;
        waits[at].key = key;
        waits[at].len = value.len() as u8;
        waits[at].value[..value.len()].copy_from_slice(value);
        Some(())
    });
    if noted.is_some() {
        CHANGED.signal(());
    } else {
        log_println!("[SAVE] key {} not saved: too many values are waiting to be written", key);
    }
}

pub fn set_bool(key: u16, value: bool) {
    set_bytes(key, &[value as u8]);
}

pub fn set_u8(key: u16, value: u8) {
    set_bytes(key, &[value]);
}

pub fn set_i16(key: u16, value: i16) {
    set_bytes(key, &value.to_le_bytes());
}

enum Wrote {
    /// Nothing is waiting.
    Nothing,
    /// A step was done, or a value written, and there may be more.
    More,
    /// Not now. `true`: it will be allowed soon.
    Refused(bool),
}

/// Writes one page at most for the first value that is waiting.
fn write_one() -> Wrote {
    let Some(next) = WAITS.lock(|waits| waits.borrow().iter().find(|wait| wait.key != 0).copied()) else {
        return Wrote::Nothing;
    };
    let value = &next.value[..next.len as usize];
    let result = with_store(true, |store, chip, reserve, page| (store.put(chip, reserve, page, next.key, value), store.status()));
    let done = match result {
        Ok((Ok(Put::More), _)) => return Wrote::More,
        Ok((Ok(Put::Written { block, page }), status)) => {
            log_println!("[SAVE] wrote key {} ({} bytes): block {} page {}, {}% used", next.key, next.len, block, page, status.used_pct);
            true
        }
        Ok((Ok(Put::Same), _)) => true,
        Ok((Err(SaveError::Refused), _)) => {
            log_println!("[SAVE] key {} not saved: the store does not take it", next.key);
            true
        }
        Ok((Err(_), status)) => {
            if !SAID_REFUSED.swap(true, Relaxed) {
                say_status(status);
            }
            return Wrote::Refused(false);
        }
        Err(why) => {
            if !SAID_REFUSED.swap(true, Relaxed) {
                log_println!("[SAVE] not written yet: {}; it is kept in memory and tried again", why);
            }
            // Just started, or an update: it will be allowed soon (or the update restarts us).
            let soon = io_local_hal::time::now_ms() < 80_000 || io_local_bt::bulk::paused() || crate::FAST_OTA_ACTIVE.load(Relaxed);
            return Wrote::Refused(soon);
        }
    };
    if done {
        SAID_REFUSED.store(false, Relaxed);
        // Let go of it, unless it was changed again meanwhile.
        WAITS.lock(|waits| {
            let mut waits = waits.borrow_mut();
            if let Some(wait) = waits.iter_mut().find(|wait| wait.key == next.key && wait.len == next.len && wait.value == next.value) {
                wait.key = 0;
            }
        });
    }
    Wrote::More
}

/// Writes everything that is waiting, now: before a restart the glasses chose. Does nothing
/// while an update is running (the store never writes then).
pub fn flush(why: &str) {
    for _ in 0..200 {
        match write_one() {
            Wrote::More => {}
            Wrote::Nothing => return,
            Wrote::Refused(_) => {
                log_println!("[SAVE] {}: what was waiting could not be written and is lost with the restart", why);
                return;
            }
        }
    }
}

/// Whether a value of `key` is still waiting to be written.
pub fn waits(key: u16) -> bool {
    WAITS.lock(|waits| waits.borrow().iter().any(|wait| wait.key == key))
}

/// Notes a value and writes it now: whether it is on the storage chip. For what has to be there
/// before the next thing is done. If it is not, it waits to be written like any other.
pub fn save_now(key: u16, value: &[u8]) -> bool {
    set_bytes(key, value);
    for _ in 0..200 {
        if !waits(key) {
            // Written, or never noted: only what the chip gives back counts.
            let mut back = [0u8; MAX_VALUE];
            let len = with_store(false, |store, chip, _, _| store.get(chip, key, &mut back)).ok().flatten();
            return len.is_some_and(|len| back[..len] == *value);
        }
        if !matches!(write_one(), Wrote::More) {
            return false;
        }
    }
    false
}

/// The task that writes. It waits for a change and has nothing to do until one.
#[embassy_executor::task]
pub async fn task() {
    loop {
        CHANGED.wait().await;
        // Changes that follow closely are one write.
        loop {
            Timer::after(Duration::from_millis(WRITE_AFTER_MS)).await;
            if !CHANGED.signaled() {
                break;
            }
            CHANGED.reset();
        }
        loop {
            match write_one() {
                Wrote::Nothing => break,
                // One page a turn: everything else runs in between.
                Wrote::More => Timer::after(Duration::from_millis(20)).await,
                Wrote::Refused(soon) => Timer::after(Duration::from_millis(if soon { AGAIN_SOON_MS } else { AGAIN_LATER_MS })).await,
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// The settings that are saved.
// ---------------------------------------------------------------------------------------

/// "Motion": one byte, 1 Full (as it comes), 0 Reduced. The next free number after those
/// in `io_local_storage::saved_log::key`, which is where it belongs with the others.
const KEY_MOTION: u16 = 5;

/// How the two eyes' pictures are lined up: `EyeFit::to_bytes`, 4 bytes. It has no number in
/// `io_local_storage::saved_log::key` yet. With `None` nothing is read or written: it holds until
/// the glasses restart, and is then as it comes.
const KEY_EYES: Option<u16> = Some(io_local_storage::saved_log::key::EYES);

/// The wearer had them lined up, on the glasses or in Lens.
pub fn keep_eyes(eyes: EyeFit) {
    match KEY_EYES {
        Some(key) => set_bytes(key, &eyes.to_bytes()),
        None => log_println!("[SAVE] eyes {} {} {}: no place to save them yet", eyes.left as i32, eyes.right as i32, eyes.closer as i32),
    }
}

fn load_eyes() -> Option<EyeFit> {
    let mut bytes = [0u8; EyeFit::BYTES];
    (get_bytes(KEY_EYES?, &mut bytes)? == EyeFit::BYTES).then(|| EyeFit::from_bytes(&bytes))?
}

fn switches(sys: &SystemSnapshot) -> u8 {
    sys.look_around as u8 | (sys.dwell_open as u8) << 1 | (sys.motion_full as u8) << 2 | (sys.factory_depth as u8) << 3
        | (sys.extra_memory as u8) << 4
        | (sys.agents as u8) << 5
}

/// At the start, before anything is drawn: the saved switches into the shell's settings.
pub fn load_settings(sys: &mut SystemSnapshot) {
    start();
    // Each switch as it was saved, or as it comes: look around on, hold to open off, motion full,
    // factory depth off.
    sys.look_around = get_bool(key::LOOK_AROUND, sys.look_around);
    sys.dwell_open = get_bool(key::HOLD_TO_OPEN, sys.dwell_open);
    sys.motion_full = get_bool(KEY_MOTION, sys.motion_full);
    sys.factory_depth = get_bool(key::FACTORY_DEPTH, sys.factory_depth);
    sys.crown_level = get_u8(key::CROWN_LEVEL, sys.crown_level).min(2);
    sys.extra_memory = crate::extra_memory::load();
    sys.eyes = load_eyes().unwrap_or(sys.eyes);
    sys.agents = get_bool(key::AGENTS, sys.agents);
    let mut rules = [0u8; AlertRules::BYTES];
    if get_bytes(key::ALERTS, &mut rules) == Some(AlertRules::BYTES) {
        sys.alerts = AlertRules::from_bytes(&rules).unwrap_or(sys.alerts);
    }
    ALERTS.lock(|kept| kept.set(sys.alerts));
    crate::wearer::load();
    crate::clock::load();
    CROWN.store(sys.crown_level, Relaxed);
    SWITCHES.store(switches(sys), Relaxed);
    log_println!(
        "[SAVE] look around {}, hold to open {}, motion full {}, factory depth {}, crown {}, extra memory {}, agents {}",
        sys.look_around as u8, sys.dwell_open as u8, sys.motion_full as u8, sys.factory_depth as u8, sys.crown_level, sys.extra_memory as u8, sys.agents as u8
    );
}

/// Each turn of the display's loop: notes a switch that has changed. One compare when none has.
pub fn watch(sys: &SystemSnapshot) {
    let now = switches(sys);
    let was = SWITCHES.swap(now, Relaxed);
    if (now ^ was) & 1 != 0 {
        set_bool(key::LOOK_AROUND, sys.look_around);
    }
    if (now ^ was) & 2 != 0 {
        set_bool(key::HOLD_TO_OPEN, sys.dwell_open);
    }
    if (now ^ was) & 4 != 0 {
        set_bool(KEY_MOTION, sys.motion_full);
    }
    if (now ^ was) & 8 != 0 {
        set_bool(key::FACTORY_DEPTH, sys.factory_depth);
    }
    if (now ^ was) & 16 != 0 {
        // It has more than on and off to save.
        crate::extra_memory::switched(sys.extra_memory);
    }
    if (now ^ was) & 32 != 0 {
        set_bool(key::AGENTS, sys.agents);
    }
    if ALERTS.lock(|kept| kept.replace(sys.alerts)) != sys.alerts {
        set_bytes(key::ALERTS, &sys.alerts.to_bytes());
    }
    if CROWN.swap(sys.crown_level, Relaxed) != sys.crown_level {
        set_u8(key::CROWN_LEVEL, sys.crown_level);
    }
}

/// Whether the store can be read now. It cannot while the storage chip is busy with
/// something else or has not answered yet: "nothing is saved" is only true once this is.
pub fn readable() -> bool {
    with_store(false, |_, _, _, _| ()).is_ok()
}

/// What the battery-powered chips held at a good moment, for `held.rs`. `None`: the store cannot
/// be read now.
pub fn held_load() -> Option<Result<held::Record, held::Unusable>> {
    readable().then(|| held::Record::from_parts(|n, part| get_bytes(key::HELD + n as u16, part)))
}

/// Notes it to be saved. If the power goes between its parts they do not check together, and
/// another is taken at the next start.
pub fn held_save(record: &mut held::Record) {
    for (n, part) in record.sealed().chunks_exact(held::PART).enumerate() {
        set_bytes(key::HELD + n as u16, part);
    }
}

/// What the compass has learnt and is worth keeping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompassSaved {
    /// The glasses' own magnetism: the fitted sphere's centre and radius, microtesla.
    pub centre: [f32; 3],
    pub radius: f32,
    /// From the guided set-up, if it has been done: the way the head faces in the sensors' axes.
    pub forward: Option<[f32; 3]>,
}

fn floats<const N: usize>(bytes: &[u8]) -> Option<[f32; N]> {
    let mut out = [0.0f32; N];
    for (at, value) in out.iter_mut().enumerate() {
        *value = f32::from_le_bytes([bytes[at * 4], bytes[at * 4 + 1], bytes[at * 4 + 2], bytes[at * 4 + 3]]);
    }
    out.iter().all(|value| value.is_finite()).then_some(out)
}

/// For `compass.rs`, once [`readable`] says the store can be read: what was saved, if anything
/// was. `None`: no fit is saved (a mapping alone is of no use without one). A mapping saved
/// as mirrored, or as all zeros (the set-up was cleared), is none.
pub fn compass_load() -> Option<CompassSaved> {
    let mut fit = [0u8; 16];
    if get_bytes(key::COMPASS_FIT, &mut fit) != Some(16) {
        return None;
    }
    let [x, y, z, radius] = floats::<4>(&fit)?;
    let mut map = [0u8; 13];
    let forward = if get_bytes(key::COMPASS_MAP, &mut map) == Some(13) && map[12] == 0 {
        floats::<3>(&map[..12]).filter(|forward| forward.iter().any(|part| *part != 0.0))
    } else {
        None
    };
    Some(CompassSaved { centre: [x, y, z], radius, forward })
}

/// For `compass.rs`, when the calibration it keeps has changed (a set-up, or one sent by the
/// phone: never the fit that goes on in the background). Each part is noted to be written
/// only if it is not what is saved already.
pub fn compass_save(saved: &CompassSaved) {
    let mut fit = [0u8; 16];
    for (at, value) in [saved.centre[0], saved.centre[1], saved.centre[2], saved.radius].iter().enumerate() {
        fit[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    // All zeros: no mapping (the set-up was cleared).
    let mut map = [0u8; 13];
    for (at, value) in saved.forward.unwrap_or([0.0; 3]).iter().enumerate() {
        map[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut held = [0u8; 16];
    if get_bytes(key::COMPASS_FIT, &mut held) != Some(16) || held != fit {
        set_bytes(key::COMPASS_FIT, &fit);
    }
    let was = get_bytes(key::COMPASS_MAP, &mut held);
    if (was.is_some() || saved.forward.is_some()) && (was != Some(13) || held[..13] != map) {
        set_bytes(key::COMPASS_MAP, &map);
    }
}

/// No declination is known: what is saved in its place.
const NO_DECLINATION: i16 = i16::MIN;

/// The declination (`None`: not known) and the trim from the walking check, degrees, as saved.
/// `None`: nothing is saved.
pub fn north_load() -> Option<(Option<f32>, f32)> {
    let mut held = [0u8; 4];
    if get_bytes(key::COMPASS_NORTH, &mut held) != Some(4) {
        return None;
    }
    let declination = i16::from_le_bytes([held[0], held[1]]);
    let trim = i16::from_le_bytes([held[2], held[3]]);
    Some(((declination != NO_DECLINATION).then_some(declination as f32 / 10.0), trim as f32 / 10.0))
}

/// Notes them to be saved, in tenths of a degree.
pub fn north_save(declination: Option<f32>, trim: f32) {
    let tenths = |deg: f32| libm::roundf(deg * 10.0) as i16;
    let mut value = [0u8; 4];
    value[..2].copy_from_slice(&declination.map_or(NO_DECLINATION, tenths).to_le_bytes());
    value[2..].copy_from_slice(&tenths(trim).to_le_bytes());
    let mut held = [0u8; 4];
    if get_bytes(key::COMPASS_NORTH, &mut held) != Some(4) || held != value {
        set_bytes(key::COMPASS_NORTH, &value);
    }
}
