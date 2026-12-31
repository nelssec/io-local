//! The time of day, the alarms, and the timers over a restart, on the glasses.
//!
//! What they do is in `io_local_app_sdk::{clock, alarms}`, tested on the host. This file joins it
//! to the chips and the other tasks: the sensors task comes round here ([`Keeper::step`]) to read
//! the power chip's calendar, ring what is due and blink the light; the display task takes the time
//! and what rings before each tick ([`tell`]); the link hands over what the phone says
//! ([`message`]). Of the calendar it only reads, while `calendar::SET_THE_CALENDAR` is off.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use critical_section::Mutex;
use io_local_app_dashboard::{MAX_TIMERS, TimerOver};
use io_local_app_sdk::alarms::{Alarms, LIST, STATE, Turn};
use io_local_app_sdk::clock::{Clock, KEPT, Kept, LOOK_MS, Seen, Watch};
use io_local_hal::calendar::{self, CalendarTime};
use io_local_hal::log_println;
use io_local_hal::time::now_ms;
use io_local_protocol::alarms::{AlarmsMessage, AlarmsTold};
use io_local_protocol::notify::{NotificationToast, NotifyAppKind, NotifyMessage};
use io_local_protocol::system::{ClockSync, SystemMessage};
use io_local_protocol::time::{civil, seconds};
use io_local_shell::IoLocalShell;
use io_local_storage::saved_log::key;

use crate::events::{BleOutbound, OsEvent, post_ble_outbound, post_os_event};
use crate::{rest, saved};

struct State {
    clock: Clock,
    alarms: Option<Alarms>,
    kept: Option<Kept>,
    /// The phone has told the time since the calendar was last looked at for it.
    told: bool,
}

static STATE_OF: Mutex<RefCell<State>> =
    Mutex::new(RefCell::new(State { clock: Clock::UNKNOWN, alarms: None, kept: None, told: false }));
/// The settings have been read from the storage chip.
static LOADED: AtomicBool = AtomicBool::new(false);

fn with<R>(work: impl FnOnce(&mut State) -> R) -> R {
    critical_section::with(|cs| work(&mut STATE_OF.borrow(cs).borrow_mut()))
}

/// At the start: the alarms and what is known of the calendar, as saved.
pub fn load() {
    let (mut list, mut state, mut kept) = ([0; LIST], [0; STATE], [0; KEPT]);
    let list_len = saved::get_bytes(key::ALARMS, &mut list).unwrap_or(0);
    let state_len = saved::get_bytes(key::ALARM_STATE, &mut state).unwrap_or(0);
    let kept_len = saved::get_bytes(key::CLOCK, &mut kept).unwrap_or(0);
    let alarms = Alarms::load(&list[..list_len], &state[..state_len]);
    let set = alarms.list().iter().filter(|alarm| alarm.on).count();
    let kept = Kept::decode(&kept[..kept_len]);
    log_println!("[CLOCK] saved: {} alarms on, calendar known {}", set, kept.is_some() as u8);
    with(|now| (now.alarms, now.kept) = (Some(alarms), kept));
    LOADED.store(true, Relaxed);
    rest::nudge();
}

/// Alarms changed: what is new of them is written, the phone hears of it, and the sensors and
/// display tasks look again.
fn alarms_changed() {
    let (list, state) = with(|now| now.alarms.as_ref().map(|alarms| (alarms.save_list(), alarms.save_state()))).unzip();
    if let (Some(list), Some(state)) = (list, state) {
        // One that is on the chip already is not written again.
        saved::set_bytes(key::ALARMS, &list);
        saved::set_bytes(key::ALARM_STATE, &state);
    }
    post_ble_outbound(BleOutbound::Alarms);
    look_again();
}

fn look_again() {
    rest::nudge();
    post_os_event(OsEvent::TimerTick);
}

/// How the alarms stand, for the phone.
pub fn told() -> AlarmsTold {
    let saved = !saved::waits(key::ALARMS);
    let up = now_ms();
    with(|now| {
        let clock = now.clock.utc(up).is_some();
        now.alarms.as_ref().map(|alarms| alarms.told(clock, saved)).unwrap_or_default()
    })
}

/// Something about the time or the alarms from the phone. False if it is about neither.
pub fn message(message: &SystemMessage) -> bool {
    let up = now_ms();
    match message {
        SystemMessage::ClockSync(time) => {
            with(|now| now.clock.set_local(time, up));
            crate::link_ends::told(time);
            look_again();
        }
        SystemMessage::TimeSync(sync) => {
            with(|now| {
                let before = now.clock.utc(up).map(|_| now.clock.zone).or(now.kept.map(|kept| kept.zone));
                now.clock.set(sync.utc, sync.ms, sync.zone, up);
                now.told = true;
                if before.is_some_and(|zone| zone.offset_at(sync.utc) != sync.zone.offset_at(sync.utc))
                    && let Some(alarms) = &mut now.alarms
                {
                    alarms.zone_changed(sync.utc);
                }
            });
            look_again();
        }
        SystemMessage::Alarms(ask) => {
            let changed = with(|now| {
                let utc = now.clock.utc(up);
                now.alarms.as_mut().is_some_and(|alarms| alarms.take(ask, utc))
            });
            if changed {
                alarms_changed();
            } else if !matches!(ask, AlarmsMessage::Told(_)) {
                post_ble_outbound(BleOutbound::Alarms);
            }
        }
        _ => return false,
    }
    true
}

/// The wearer answered what rings.
pub fn answer(stop: bool) {
    let up = now_ms();
    let changed = with(|now| {
        let utc = now.clock.utc(up)?;
        let alarms = now.alarms.as_mut()?;
        Some(if stop { alarms.stop(utc) } else { alarms.snooze(utc) })
    });
    log_println!("[CLOCK] alarm {} on the glasses", if stop { "stopped" } else { "put off" });
    if changed == Some(true) {
        alarms_changed();
    }
}

fn minute(time: &ClockSync) -> u16 {
    time.hour as u16 * 60 + time.minute as u16
}

/// The time and the alarms into the shell: before every tick and every event.
pub fn tell(shell: &mut IoLocalShell) {
    let up = now_ms();
    let (time, ms, rings, next, missed) = with(|now| {
        let utc = now.clock.utc(up);
        let next = utc.zip(now.alarms.as_ref()).and_then(|(utc, alarms)| alarms.next(utc, &now.clock.zone));
        let next = next.map(|due| minute(&civil(now.clock.zone.local(due))));
        let alarms = now.alarms.as_ref();
        (now.clock.local(up), now.clock.ms(up), alarms.and_then(Alarms::rings), next, alarms.and_then(Alarms::missed))
    });
    if let Some(time) = &time {
        io_local_app_dashboard::clock(time.hour, time.minute);
    }
    shell.set_clock(time, ms);
    shell.set_alarms(rings, next, missed);
}

/// The time for the dashboard alone: a notification is stamped with it, with the display off too.
pub fn tell_dashboard() {
    if let Some(time) = with(|now| now.clock.local(now_ms())) {
        io_local_app_dashboard::clock(time.hour, time.minute);
    }
}

/// The time by the clock on the wall in seconds from the start of 2020, 0 while it is not known.
pub fn since_2020() -> u32 {
    let time = with(|now| now.clock.local(now_ms()));
    time.and_then(|time| seconds(&time)).map_or(0, |count| count.saturating_sub(io_local_app_dashboard::YEAR_2020))
}

/// Calendar seconds, if the registers hold a date.
fn calendar_seconds(words: Option<[u16; 4]>) -> Option<u32> {
    let CalendarTime { year, month, day, weekday, hour, minute, second } = calendar::decode(words?)?;
    seconds(&ClockSync { year, month, day, weekday, hour, minute, second })
}

/// How long the light blinks for something that waits for the glasses to be opened.
const BLINK_MS: u64 = 60_000;
const BLINK_HALF_MS: u64 = 500;
/// Bytes of the timers in the store: a version, then for each its end in UTC and its number.
const TIMERS: usize = 1 + 8 * MAX_TIMERS;
/// A timer that ended longer ago than this while the glasses were off is not told of.
const TIMER_LATE_S: u32 = 30 * 60;

/// The sensors task's part.
pub struct Keeper {
    watch: Watch,
    /// The calendar and the time since the start, when last logged.
    logged: Option<(u32, u64)>,
    log_at: u64,
    blink_until: u64,
    /// The light blinks for a timer, which is over once the glasses are opened.
    blink_timer: bool,
    /// The numbers of the timers as saved.
    timers: [u32; MAX_TIMERS],
}

impl Keeper {
    pub const fn new() -> Self {
        Self { watch: Watch::new(), logged: None, log_at: 0, blink_until: 0, blink_timer: false, timers: [0; MAX_TIMERS] }
    }

    /// Each time the sensors task comes round. `open`: the wearer can see the display. Returns
    /// how long the task may wait at most.
    pub fn step(&mut self, open: bool) -> u64 {
        let up = now_ms();
        let mut wait = u64::MAX;
        if LOADED.load(Relaxed) && !self.watch.over {
            wait = LOOK_MS;
            self.look(up);
        } else if self.watch.over && with(|now| core::mem::take(&mut now.told)) {
            self.compare(up);
        }
        if self.watch.over && up >= self.log_at {
            self.say(up);
        }
        self.ring_timers(open, up);
        wait.min(self.ring_alarms(open, up)).min(self.blink_wait(up))
    }

    /// Just after the start: whether the calendar runs, and with it what time it is.
    fn look(&mut self, up: u64) {
        let words = calendar::read();
        let Seen::Runs(shown) = self.watch.look(calendar_seconds(words), up) else {
            if self.watch.over {
                log_println!("[CLOCK] at the start the calendar does not run or holds no date");
            }
            return;
        };
        let (utc, known) = with(|now| {
            let utc = now.kept.and_then(|kept| kept.utc(shown));
            let known = now.clock.utc(up).is_some();
            if let (Some(utc), Some(kept), false) = (utc, now.kept, known) {
                now.clock.set(utc, 0, kept.zone, up);
            }
            (utc, known)
        });
        log_println!("[CLOCK] at the start the calendar runs; the time from it {}, from the phone {}", utc.is_some() as u8, known as u8);
        if let Some(utc) = utc.filter(|_| !known) {
            self.restore_timers(utc, up);
            look_again();
        }
    }

    /// The phone has told the time: how far the calendar is from it, saved if that is news.
    fn compare(&mut self, up: u64) {
        let Some(utc) = with(|now| now.clock.utc(up)) else { return };
        let mut shown = calendar_seconds(calendar::read());
        if calendar::SET_THE_CALENDAR && shown.is_none_or(|shown| shown.abs_diff(utc) >= 2) {
            let ClockSync { year, month, day, weekday, hour, minute, second } = civil(utc);
            let set = calendar::set(&CalendarTime { year, month, day, weekday, hour, minute, second });
            shown = calendar_seconds(calendar::read());
            log_println!("[CLOCK] the calendar set to UTC: {}", set as u8);
        }
        let Some(shown) = shown else { return };
        let news = with(|now| {
            let kept = Kept::new(utc, shown, now.clock.zone);
            kept.worth_saving(now.kept.as_ref()).then(|| *now.kept.insert(kept))
        });
        if let Some(kept) = news {
            log_println!("[CLOCK] the calendar is {} s behind UTC, {} minutes to add here: saved", kept.ahead, kept.zone.offset_at(utc));
            saved::set_bytes(key::CLOCK, &kept.encode());
        }
    }

    /// Once a minute: the registers as they are, and how far they went against the glasses'
    /// own clock. Three of these lines, over a restart and a long hold, say all there is to know.
    fn say(&mut self, up: u64) {
        self.log_at = up + 60_000;
        let Some(words) = calendar::read() else {
            log_println!("[CLOCK] the calendar did not answer");
            self.logged = None;
            return;
        };
        let shown = calendar_seconds(Some(words));
        let moved = shown.zip(self.logged).map_or(-1, |(shown, (last, _))| shown.wrapping_sub(last) as i32);
        let ran = self.logged.map_or(0, |(_, at)| ((up - at + 500) / 1000) as u32);
        self.logged = shown.map(|shown| (shown, up));
        let utc = with(|now| now.clock.utc(up));
        log_println!(
            "[CLOCK] 17D={:04X} 17E={:04X} 17F={:04X} 180={:04X}, moved {} s in {} s; time known {}, {} s from it",
            words[0], words[1], words[2], words[3], moved, ran, utc.is_some() as u8,
            utc.zip(shown).map_or(0, |(utc, shown)| utc.wrapping_sub(shown) as i32)
        );
    }

    fn ring_alarms(&mut self, open: bool, up: u64) -> u64 {
        let stepped = with(|now| {
            let utc = now.clock.utc(up)?;
            let zone = now.clock.zone;
            let alarms = now.alarms.as_mut()?;
            let turn = alarms.step(utc, up, open, &zone);
            let busy = alarms.told(true, true).ringing != 0;
            // The second after the next one is due; while one rings or waits, every second.
            let wait = if busy { 1_000 } else { alarms.next(utc, &zone).map_or(u64::MAX, |due| now.clock.up_at(due).saturating_sub(up).max(20)) };
            Some((turn, busy, wait))
        });
        let Some((turn, busy, wait)) = stepped else { return u64::MAX };
        if !busy && !self.blink_timer {
            self.blink_until = 0;
        }
        if let Some(turn) = turn {
            log_println!("[CLOCK] alarm: {:?}", turn);
            if matches!(turn, Turn::Ring(_) | Turn::Hold) {
                (self.blink_until, self.blink_timer) = (up + BLINK_MS, false);
            }
            alarms_changed();
        }
        wait
    }

    /// Timers the phone started are counted down by this clock. One that has run out gets a
    /// banner, which wakes the display; with the glasses folded the light blinks, and the banner
    /// comes as they are opened.
    fn ring_timers(&mut self, open: bool, up: u64) {
        io_local_app_dashboard::uptime(up as u32);
        while let Some(over) = io_local_app_dashboard::timer_over(open) {
            match over {
                TimerOver::Held => (self.blink_until, self.blink_timer) = (up + BLINK_MS, true),
                TimerOver::Say(words) => {
                    let mut sender = heapless::String::new();
                    let _ = sender.push_str("Timer done");
                    let mut preview = heapless::String::new();
                    let _ = preview.push_str(words.as_str());
                    post_os_event(OsEvent::NotifyMsg(NotifyMessage::Toast(NotificationToast {
                        id: io_local_app_sdk::OWN_TOAST_ID,
                        app: NotifyAppKind::Calendar,
                        ttl_ms: 10_000,
                        sender,
                        preview,
                        icon_16x16: None,
                    })));
                }
            }
        }
        if open && self.blink_timer {
            (self.blink_until, self.blink_timer) = (0, false);
        }
        self.save_timers(up);
    }

    /// Saved when one begins, ends or is cancelled, if the time is known.
    fn save_timers(&mut self, up: u64) {
        let mut numbers = [0; MAX_TIMERS];
        for (number, (_, ends_at)) in numbers.iter_mut().zip(io_local_app_dashboard::board().timers_to_save()) {
            // 0 is no timer here.
            *number = ends_at + 1;
        }
        if numbers == self.timers {
            return;
        }
        let Some(utc) = with(|now| now.clock.utc(up)) else { return };
        self.timers = numbers;
        let mut out = [0; TIMERS];
        out[0] = 1;
        let mut len = 1;
        for (ends_ms, ends_at) in io_local_app_dashboard::board().timers_to_save() {
            let left_s = (ends_ms.wrapping_sub(up as u32) as i32).max(0) as u32 / 1000;
            out[len..len + 4].copy_from_slice(&(utc + left_s).to_le_bytes());
            out[len + 4..len + 8].copy_from_slice(&ends_at.to_le_bytes());
            len += 8;
        }
        saved::set_bytes(key::TIMERS, &out[..len]);
    }

    fn restore_timers(&mut self, utc: u32, up: u64) {
        let mut held = [0; TIMERS];
        let len = saved::get_bytes(key::TIMERS, &mut held).unwrap_or(0);
        if len == 0 || held[0] != 1 {
            return;
        }
        let word = |bytes: &[u8]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let saved = held[1..len].chunks_exact(8).map(|timer| (word(timer), word(&timer[4..])));
        let running = saved.filter(|(ends, _)| ends.saturating_add(TIMER_LATE_S) > utc && *ends <= utc.saturating_add(86_400));
        io_local_app_dashboard::restore_timers(
            running.map(|(ends, ends_at)| ((up as u32).wrapping_add((ends.wrapping_sub(utc)).wrapping_mul(1000)), ends_at)),
        );
        // What is saved is compared with again: one that is over is taken out.
        self.timers = [u32::MAX; MAX_TIMERS];
    }

    /// Whether the light is lit now; `None` when nothing blinks.
    pub fn light(&self) -> Option<bool> {
        let left = self.blink_until.checked_sub(now_ms())?;
        (left > 0).then_some(left / BLINK_HALF_MS % 2 == 1)
    }

    fn blink_wait(&self, up: u64) -> u64 {
        match self.blink_until.saturating_sub(up) {
            0 => u64::MAX,
            left => left % BLINK_HALF_MS + 1,
        }
    }
}
