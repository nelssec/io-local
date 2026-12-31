//! What the app menu does, with nothing drawn and no hardware: which item is chosen, where the
//! head is along the row, the ring that opens an item by resting on it, and going home when
//! left alone. The head and the crown's steps go into one [`TiltSelect`].

use io_local_app_sdk::tilt::{TiltConfig, TiltSelect};

/// Degrees of yaw from one item to the next, and the slack round each item's middle.
/// The menu opens in the middle of the row, and the head moves the choice five items at most
/// from where it last rested: so both ends are one turn from the Dashboard, 32 degrees to the left
/// and to the right (25.6 to the right where the row has no Agents), which is as far as a head turns
/// with ease. A head that looks far away does not run the row out.
pub const ROW: TiltConfig = TiltConfig { deg_per_item: 6.4, dead_deg: 1.5, reach: 5 };
/// Left alone this long, the menu goes back to the dashboard.
pub const IDLE_HOME_S: f32 = 8.0;
/// "Hold to open": the head rests this long on an item before the ring starts,
pub const DWELL_SETTLE_S: f32 = 0.4;
/// and the ring fills over this long, and then the item opens.
pub const DWELL_FILL_S: f32 = 1.2;
/// The ring is dropped when the head moves this far from where it came to rest,
pub const DWELL_MOVE_DEG: f32 = 2.0;
/// or turns faster than this (or the wearer walks).
pub const DWELL_MAX_DPS: f32 = 15.0;

/// What a step of time or an input led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEvent {
    None,
    /// Another item is chosen.
    Moved,
    /// Open the item with this index.
    Open(u8),
    /// Nothing was done for [`IDLE_HOME_S`]: back to the dashboard.
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Menu {
    tilt: TiltSelect,
    idle_s: f32,
    went_home: bool,
    /// The wearer has moved the choice since the menu opened. Until then nothing opens by
    /// itself: the item the menu opens on is not one the wearer chose.
    chose: bool,
    settle_s: f32,
    fill_s: f32,
    rest_deg: f32,
    opened: bool,
}

impl Menu {
    pub const fn new() -> Self {
        Self {
            tilt: TiltSelect::new(ROW),
            idle_s: 0.0,
            went_home: false,
            chose: false,
            settle_s: 0.0,
            fill_s: 0.0,
            rest_deg: 0.0,
            opened: false,
        }
    }

    /// The menu comes up with `count` items and `start` chosen; the yaw of the head's next
    /// reading is the middle of it.
    pub fn open(&mut self, count: u8, start: u8) {
        self.tilt.open(count, start);
        self.idle_s = 0.0;
        self.went_home = false;
        self.chose = false;
        self.opened = false;
        self.drop_ring();
    }

    pub const fn selected(&self) -> u8 {
        self.tilt.selected()
    }

    #[cfg(test)]
    pub const fn count(&self) -> u8 {
        self.tilt.count()
    }

    /// Where the head is along the row, in items.
    pub const fn position(&self) -> f32 {
        self.tilt.position()
    }

    pub const fn walking(&self) -> bool {
        self.tilt.walking()
    }

    /// How full the ring is, `0.0..=1.0`, once it has started.
    pub fn ring(&self) -> Option<f32> {
        (self.fill_s > 0.0).then(|| (self.fill_s / DWELL_FILL_S).min(1.0))
    }

    /// The head is coming to rest or the ring is filling: time has to be followed closely.
    pub fn dwelling(&self, dwell: bool) -> bool {
        dwell && self.chose && !self.opened && !self.tilt.walking()
    }

    fn drop_ring(&mut self) {
        self.settle_s = 0.0;
        self.fill_s = 0.0;
        self.rest_deg = self.tilt.turn_deg();
    }

    fn chosen(&mut self, moved: bool) -> MenuEvent {
        if moved {
            self.idle_s = 0.0;
            self.went_home = false;
            self.chose = true;
            self.drop_ring();
            MenuEvent::Moved
        } else {
            MenuEvent::None
        }
    }

    /// A reading of the head: yaw growing to the RIGHT, its rate, and the pitch rate. `hold`:
    /// a banner is up or the display is only now coming on, and nothing follows the head.
    pub fn motion(&mut self, right_deg: f32, right_dps: f32, pitch_dps: f32, hold: bool) -> MenuEvent {
        if hold {
            self.tilt.let_go();
            self.drop_ring();
            return MenuEvent::None;
        }
        let moved = self.tilt.motion(right_deg, right_dps, pitch_dps);
        self.chosen(moved)
    }

    /// Steps of the crown or a ring. Always work, and come round the ends of the row (one
    /// step back from the first item is the last); the step itself counts as something done.
    pub fn step(&mut self, n: i32) -> MenuEvent {
        self.idle_s = 0.0;
        self.went_home = false;
        self.drop_ring();
        let moved = self.tilt.step_round(n);
        self.chosen(moved)
    }

    /// A press or a tap: open what is chosen.
    pub fn press(&mut self) -> MenuEvent {
        self.idle_s = 0.0;
        self.opened = true;
        MenuEvent::Open(self.tilt.selected())
    }

    /// Go on by `dt_s`. `dwell`: "Hold to open" is switched on.
    pub fn tick(&mut self, dt_s: f32, dwell: bool) -> MenuEvent {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return MenuEvent::None;
        }
        let moved = self.tilt.tick(dt_s);
        if moved {
            return self.chosen(true);
        }
        if self.opened {
            return MenuEvent::None;
        }
        if self.dwelling(dwell) {
            let off = self.tilt.turn_deg() - self.rest_deg;
            let rate = self.tilt.rate_dps();
            if libm::fabsf(off) >= DWELL_MOVE_DEG || libm::fabsf(rate) > DWELL_MAX_DPS {
                self.drop_ring();
            } else if self.settle_s < DWELL_SETTLE_S {
                self.settle_s += dt_s;
            } else {
                self.fill_s += dt_s;
                if self.fill_s >= DWELL_FILL_S {
                    self.opened = true;
                    return MenuEvent::Open(self.tilt.selected());
                }
            }
        } else {
            self.drop_ring();
        }
        self.idle_s += dt_s;
        if self.idle_s >= IDLE_HOME_S && !self.went_home {
            self.went_home = true;
            return MenuEvent::Home;
        }
        MenuEvent::None
    }
}

impl Default for Menu {
    fn default() -> Self {
        Self::new()
    }
}
