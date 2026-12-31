//! The map of the Navigation page as a driver sees the road: lying flat and going off towards a
//! horizon, always the way the car goes. Whole numbers throughout, and nothing but lines; it is
//! drawn when the phone says that the car moved, about once a second.

use io_local_ui::{RectF, RenderBackend, StereoPainter, luma};

use crate::board::{MapPoint, Pose};
use crate::map::inside;
use crate::{board, marks};

/// Parts of a 5 m step that places are worked out to.
const FINE: i32 = 16;
/// As far as the ground goes to one step, in the units of [`Eye::ground`].
const STEP: i32 = 127 * FINE;
/// The eye is so far behind the car.
const BEHIND: i32 = 8 * STEP;
const NEAR: i32 = 4 * STEP;
const FAR: i32 = 52 * STEP;
const MIDDLE: i32 = 270;
const HORIZON: i32 = 38;
/// Pixels, times [`STEP`]: how wide, and how far below the horizon, a thing at the distance of one step is.
const WIDE: i32 = 210;
const DEEP: i32 = 1056 * STEP;
/// How much closer each turn of the crown brings it, in sixths.
const CLOSER: [i32; crate::map::ZOOMS] = [4, 6, 9, 13, 18];

pub(crate) struct Eye {
    /// Where the car is, in parts of a step.
    at: (i32, i32),
    cos: i32,
    sin: i32,
    closer: i32,
}

fn fine(point: MapPoint) -> (i32, i32) {
    (i32::from(point.0) * FINE, i32::from(point.1) * FINE)
}

impl Eye {
    pub fn new(pose: &Pose, route: &[MapPoint], zoom: u8) -> Self {
        let at = on_route(fine(pose.at), route);
        Self { at, cos: i32::from(pose.cos), sin: i32::from(pose.sin), closer: CLOSER[usize::from(zoom).min(CLOSER.len() - 1)] }
    }

    /// Where a point of the map is on the ground: to the right of the eye, and ahead of it.
    fn ground(&self, point: MapPoint) -> (i32, i32) {
        let (east, north) = fine(point);
        let (east, north) = (east - self.at.0, north - self.at.1);
        ((east * self.cos - north * self.sin) * self.closer / 6, (east * self.sin + north * self.cos) * self.closer / 6 + BEHIND)
    }

    /// Where that is on the lens. `ahead` is [`NEAR`] or more.
    fn lens((right, ahead): (i32, i32)) -> (f32, f32) {
        ((MIDDLE + right * WIDE / ahead) as f32, (HORIZON + DEEP / ahead) as f32)
    }

    pub fn point(&self, point: MapPoint) -> Option<(f32, f32)> {
        let ground = self.ground(point);
        (NEAR..FAR).contains(&ground.1).then(|| Self::lens(ground))
    }

    /// The line between two points as far as it is in sight, and how far off its nearer end is.
    fn line(&self, a: MapPoint, b: MapPoint) -> Option<((f32, f32), (f32, f32), i32)> {
        let (a, b) = (self.ground(a), self.ground(b));
        let near = a.1.min(b.1).max(NEAR);
        Some((Self::lens(cut(a, b)?), Self::lens(cut(b, a)?), near))
    }
}

/// `a`, or where the line from it to `b` comes into sight.
fn cut(a: (i32, i32), b: (i32, i32)) -> Option<(i32, i32)> {
    let to = a.1.clamp(NEAR, FAR);
    if to == a.1 {
        return Some(a);
    }
    if (b.1 - to).signum() != (to - a.1).signum() && b.1 != to {
        return None;
    }
    let part = (i64::from(b.0 - a.0) * i64::from(to - a.1) / i64::from(b.1 - a.1)) as i32;
    Some((a.0 + part, to))
}

/// The place on the route nearest to `at`, when that is within three steps: the phone gives both to 5 m, and so
/// close to the eye the road would jump from side to side.
fn on_route(at: (i32, i32), route: &[MapPoint]) -> (i32, i32) {
    let mut best = (at, (3 * FINE) * (3 * FINE) + 1);
    // The route begins where the car is on it.
    for pair in route.windows(2).take(4) {
        let (a, b) = (fine(pair[0]), fine(pair[1]));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = dx * dx + dy * dy;
        let along = ((at.0 - a.0) * dx + (at.1 - a.1) * dy).clamp(0, long);
        let part = |d: i32| if long == 0 { 0 } else { (i64::from(d) * i64::from(along) / i64::from(long)) as i32 };
        let on = (a.0 + part(dx), a.1 + part(dy));
        let off = (on.0 - at.0) * (on.0 - at.0) + (on.1 - at.1) * (on.1 - at.1);
        if off < best.1 {
            best = (on, off);
        }
    }
    best.0
}

/// The streets, the route on them and the car, inside `panel`, in `lines` lines at most.
pub(crate) fn draw<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, panel: &RectF, eye: &Eye, lines: usize) {
    let (roads, route) = (board().roads(), board().route());
    let mut left = lines.saturating_sub(route.len() * 3 / 2 + marks::takes(board().nav_marks()));
    for nth in 0..=roads.len() {
        let (points, main) = match roads.get(nth) {
            Some(road) => (&road.points[..], road.kind < 2),
            None => {
                left = lines;
                (route, false)
            }
        };
        let on_route = nth == roads.len();
        for pair in points.windows(2) {
            let Some((a, b, near)) = eye.line(pair[0], pair[1]) else { continue };
            let (Some((a, b)), 1..) = (inside(a, b, panel), left) else { continue };
            left -= 1;
            // What is close is thicker.
            let width = match (on_route, near < 16 * STEP) {
                (true, true) => 4.0,
                (true, false) => 2.4,
                (false, true) if main => 2.2,
                _ => 1.2,
            };
            painter.stroke_line(a.0, a.1, b.0, b.1, width, on_route, if on_route { luma::BRIGHT } else if main { 102 } else { luma::SUBTLE }, 255);
        }
    }
    let (x, y) = Eye::lens((0, BEHIND));
    painter.fill_poly(&[(x, y - 13.0), (x - 12.0, y + 8.0), (x + 12.0, y + 8.0)], 0, 255);
    painter.fill_poly(&[(x, y - 10.0), (x - 9.0, y + 6.0), (x + 9.0, y + 6.0)], luma::BRIGHT, 255);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_road_goes_off_to_the_horizon() {
        // Eastwards, on a road one step to the side of where the phone says.
        let route = [(120, 129), (200, 129), (200, 60)];
        let eye = Eye::new(&Pose { at: (128, 128), cos: 0, sin: 127 }, &route, 1);
        assert_eq!(eye.at, (128 * FINE, 129 * FINE));
        let at = |x, y| eye.point((x, y)).unwrap();
        assert_eq!(at(128, 129).0, 270.0);
        assert!(at(140, 129).1 < at(130, 129).1 && at(160, 129).1 < at(140, 129).1 && at(170, 129).1 > HORIZON as f32);
        // South of it is to the right, and the further the nearer the middle.
        assert!(at(130, 125).0 > at(150, 125).0 && at(150, 125).0 > 270.0 && at(150, 133).0 < 270.0);
        // Behind, and beyond.
        assert_eq!((eye.point((120, 129)), eye.point((200, 129))), (None, None));
        // Cut where it passes the eye and where it goes out of sight; behind it nothing.
        let (a, b, _) = eye.line((100, 129), (220, 129)).unwrap();
        assert!(a.0 == 270.0 && b.0 == 270.0 && a.1 > 250.0 && b.1 < 60.0, "{a:?} {b:?}");
        assert_eq!(eye.line((100, 100), (110, 160)), None);
        assert_eq!(eye.line((220, 100), (230, 160)), None);
        // Far from the route it is where the phone says; and closer is closer.
        assert_eq!(Eye::new(&Pose { at: (128, 140), cos: 0, sin: 127 }, &route, 1).at, (128 * FINE, 140 * FINE));
        let closer = Eye::new(&Pose { at: (128, 128), cos: 0, sin: 127 }, &route, 4);
        assert!(closer.point((134, 129)).unwrap().1 < at(134, 129).1);
        // From one corner of the map to the other, as close as it goes, all still fits.
        for (cos, sin) in [(127, 0), (90, 90), (-90, 90), (-127, 0), (90, -90)] {
            for at in [(0, 0), (255, 255), (0, 255)] {
                let eye = Eye::new(&Pose { at, cos, sin }, &[], 4);
                for to in [(0, 0), (255, 255), (255, 0), (0, 255)] {
                    eye.line(at, to);
                    eye.line((128, 128), to);
                }
            }
        }
    }
}
