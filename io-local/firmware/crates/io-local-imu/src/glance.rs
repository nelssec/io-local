//! A glance up, for a hosted app that asked to be told. Apart from the wake gesture, which has its
//! own switch and works with the display off.

use libm::fabsf;

/// The head comes up past this, quicker than [`BRISK_DPS`], held about level and not while turning.
const UP_DEG: f32 = 20.0;
const LEVEL_DEG: f32 = 20.0;
const BRISK_DPS: f32 = 10.0;
/// It has to have been below this before, and again before the next.
const DOWN_DEG: f32 = 8.0;

#[derive(Default)]
pub struct Glance {
    was_down: bool,
}

impl Glance {
    pub const fn new() -> Self {
        Self { was_down: false }
    }

    /// `nod_dps`: about the axis through both ears, up above zero; `turn_dps`: about the upright one.
    #[inline(never)]
    pub fn up(&mut self, pitch_deg: f32, roll_deg: f32, nod_dps: f32, turn_dps: f32) -> bool {
        if pitch_deg < DOWN_DEG {
            self.was_down = true;
        }
        let up = self.was_down
            && pitch_deg > UP_DEG
            && nod_dps > BRISK_DPS
            && nod_dps > fabsf(turn_dps)
            && fabsf(roll_deg) < LEVEL_DEG;
        self.was_down &= !up;
        up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves the head to `to` at `dps`, 200 readings a second, and counts the glances.
    fn go(glance: &mut Glance, pitch: &mut f32, to: f32, dps: f32, roll: f32, turning: f32) -> usize {
        let step = dps / 200.0 * (to - *pitch).signum();
        let mut seen = 0;
        while (to - *pitch).abs() > step.abs() {
            *pitch += step;
            seen += glance.up(*pitch, roll, step * 200.0, turning) as usize;
        }
        seen
    }

    #[test]
    fn a_brisk_look_up_counts_once_until_the_head_was_down_again() {
        let (mut glance, mut pitch) = (Glance::default(), 0.0);
        assert_eq!(go(&mut glance, &mut pitch, 35.0, 60.0, 0.0, 5.0), 1);
        assert_eq!(go(&mut glance, &mut pitch, 15.0, 60.0, 0.0, 5.0), 0);
        assert_eq!(go(&mut glance, &mut pitch, 35.0, 60.0, 0.0, 5.0), 0, "it had not come down");
        assert_eq!(go(&mut glance, &mut pitch, 0.0, 60.0, 0.0, 5.0), 0);
        assert_eq!(go(&mut glance, &mut pitch, 35.0, 60.0, 0.0, 5.0), 1);
    }

    #[test]
    fn a_slow_rise_a_turn_a_tilted_head_and_the_bob_of_a_walk_are_none() {
        for (dps, roll, turning) in [(5.0, 0.0, 0.0), (60.0, 30.0, 0.0), (60.0, 0.0, 90.0)] {
            let (mut glance, mut pitch) = (Glance::default(), 0.0);
            assert_eq!(go(&mut glance, &mut pitch, 35.0, dps, roll, turning), 0, "{dps} {roll} {turning}");
        }
        // Up already when it is first looked at.
        assert!(!Glance::default().up(30.0, 0.0, 60.0, 0.0));
        let (mut glance, mut pitch) = (Glance::default(), 0.0);
        for _ in 0..200 {
            assert_eq!(go(&mut glance, &mut pitch, 6.0, 40.0, 3.0, 5.0) + go(&mut glance, &mut pitch, -6.0, 40.0, 3.0, 5.0), 0);
        }
    }
}
