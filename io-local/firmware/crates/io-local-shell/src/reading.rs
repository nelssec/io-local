//! Whether the wearer seems to be reading what shows, so that it does not leave under their eyes.
//!
//! Told from how the head is held ([`IoLocalShell::set_head`]), which the glasses read all the
//! while the display is on: nothing is read for this. Reading is the head still up where a look
//! brings the dashboard, or, for a banner on a display that was dark, the head kept where it
//! was. It only ever lengthens a time, up to [`toast::hold_s`].

use super::*;

/// A banner on a dark display: the head is taken as it is this long after it came, by when it
/// has been brought to it, and may then move by this much either way.
const SETTLED_S: f32 = 1.0;
const STILL_DEG: f32 = 5.0;
/// The head is up while it is past this part of the angle that wakes, and past this many
/// degrees: nobody holds it at quite the angle they woke the display with.
const UP_PART: f32 = 0.6;
const UP_LEAST_DEG: f32 = 8.0;

/// What is known of the head while something shows.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Reading {
    /// Yaw and pitch now, degrees; `None` when they are not known.
    head: Option<(f32, f32)>,
    /// How long the banner has been there.
    shown_s: f32,
    /// Where the head was when it had settled on it.
    from: Option<(f32, f32)>,
    /// How much longer than the time chosen for it a look may last, in seconds; 0 when it is not
    /// a look that has the display on.
    pub(crate) look_extra_s: f32,
}

impl IoLocalShell {
    /// Yaw and pitch of the head in degrees, or `None` when they were not read lately. Wanted
    /// before each tick while [`Self::wants_head`].
    pub fn set_head(&mut self, head: Option<(f32, f32)>) {
        self.reading.head = head;
    }

    /// Something shows that leaves by itself, sooner or later by how the head is held.
    pub fn wants_head(&self) -> bool {
        self.toast.is_to_read() || self.reading.look_extra_s > 0.0
    }

    /// The head is held up (or down, where that is what wakes the display).
    fn head_is_up(&self) -> bool {
        let least = (self.sys.wake_angle_deg as f32 * UP_PART).max(UP_LEAST_DEG);
        self.reading.head.is_some_and(|(_, pitch)| match self.sys.wake_mode {
            WakeMode::HeadUp => pitch >= least,
            WakeMode::HeadDown => pitch <= -least,
            WakeMode::Off => false,
        })
    }

    /// A banner has come, or the one that shows was turned: the head is taken anew.
    pub(crate) fn banner_came(&mut self) {
        (self.reading.shown_s, self.reading.from) = (0.0, None);
    }

    /// Before the banner's own tick.
    pub(crate) fn watch_reading(&mut self, dt_s: f32) {
        if !self.toast.is_presenting() {
            return;
        }
        self.reading.shown_s += dt_s;
        let mut reading = self.head_is_up();
        // Off, the banner has the display to itself.
        if self.power_state == PowerState::Off
            && self.reading.shown_s >= SETTLED_S
            && let Some(now) = self.reading.head
        {
            let from = *self.reading.from.get_or_insert(now);
            // Behind the wearer the yaw goes from 180 to -180.
            let turned = libm::fabsf(now.0 - from.0);
            reading |= (turned <= STILL_DEG || turned >= 360.0 - STILL_DEG) && libm::fabsf(now.1 - from.1) <= STILL_DEG;
        }
        self.toast.set_reading(reading);
    }

    /// The display has been left alone for its time; whether a look still holds it.
    pub(crate) fn look_holds(&self) -> bool {
        self.active_idle_s - ACTIVE_IDLE_SLEEP_S < self.reading.look_extra_s && self.head_is_up()
    }
}
