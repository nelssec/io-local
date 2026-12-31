//! The streets around the wearer, for the Navigation page: with no route the map alone, and while
//! a route runs the route on it. The phone sends for it what it sends for the driving screen, the
//! position and the road lines; that it is this map and not a route is said in [`FIELD_NAV`],
//! whose last part is then `map` in place of a turn. Lens sends it only while the page is open
//! (the action `map`), and nothing of it when it is switched off there.

use heapless::String;
use io_local_app_sdk::SystemSnapshot;
use io_local_ui::{RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, luma};

use crate::board::{MapPoint, Pose, clip};
use crate::{FOOTER_Y, HEADER_Y, SMALL_SIZE, TEXT_WIDTH, TEXT_X, board, home, marks, road, turns};

/// The most pieces of road drawn in one frame; one of the route takes the place of one and a half.
/// The graphics chip takes a fixed list of commands a frame (12288 words) and a piece costs about
/// 50, or 80 on the route; past that the words, drawn last, would be the part left out. Roads
/// arrive biggest first, so the ones dropped are the smallest streets. A test draws the fullest
/// frame through the real encoder.
const MAP_LINES: usize = 140;

/// Pixels to a 5 m step, for each turn of the crown closer. The second, which the page starts with, is about
/// 850 m across and 250 m up and down; past the last the grid of the map shows.
const SCALES: [f32; ZOOMS] = [2.0, 3.0, 4.5, 6.5, 9.0];
pub const ZOOMS: usize = 5;

/// As much of the title as leaves room for the clock.
const TITLE_BYTES: usize = 52;

/// Which way is up on a map: the cosine and sine of its compass bearing.
pub(crate) type Way = (f32, f32);

impl Pose {
    pub(crate) fn way(&self) -> Way {
        (f32::from(self.cos) / 127.0, f32::from(self.sin) / 127.0)
    }

    /// The same as whole degrees right of north.
    fn degrees(&self) -> f32 {
        libm::atan2f(f32::from(self.sin), f32::from(self.cos)).to_degrees()
    }
}

/// Where a map point lands on the lens with the wearer, who is `at`, at `c` and `way` up. `scale`
/// is the pixels to a 5 m step.
pub(crate) fn on_lens(point: MapPoint, at: MapPoint, (cos, sin): Way, scale: f32, c: (f32, f32)) -> (f32, f32) {
    let east = (f32::from(point.0) - f32::from(at.0)) * scale;
    let north = (f32::from(point.1) - f32::from(at.1)) * scale;
    // The heading is a compass bearing, so "ahead" is (sin, cos) in east and north.
    (c.0 + east * cos - north * sin, c.1 - east * sin - north * cos)
}

/// The part of the line from `a` to `b` that is inside `r`.
pub(crate) fn inside(a: (f32, f32), b: (f32, f32), r: &RectF) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (step, room) in [(-dx, a.0 - r.x), (dx, r.x + r.w - a.0), (-dy, a.1 - r.y), (dy, r.y + r.h - a.1)] {
        if step == 0.0 {
            if room < 0.0 {
                return None;
            }
        } else if step < 0.0 {
            from = from.max(room / step);
        } else {
            to = to.min(room / step);
        }
    }
    (from < to).then(|| ((a.0 + dx * from, a.1 + dy * from), if to < 1.0 { (a.0 + dx * to, a.1 + dy * to) } else { b }))
}

/// How much of its light a map page is drawn with: all, or at night half.
pub fn dim(sys: &SystemSnapshot) -> f32 {
    if sys.night() { 0.5 } else { 1.0 }
}

/// The roads, the route on them and the wearer at `c`, `way` up, inside `panel`. `points`: which
/// way the wearer faces or goes is known, and they are an arrow; else they are a dot.
pub(crate) fn draw_streets<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, panel: RectF, c: (f32, f32), at: MapPoint, way: Way, scale: f32, points: bool) {
    painter.stroke_rect(panel, 8.0, 1.0, luma::SUBTLE, 255);
    painter.with_clip(panel.inset_uniform(2.0), |painter| {
        let board = board();
        let (roads, route) = (board.roads(), board.route());
        // Only what is on the panel counts. The route is drawn whatever there is of roads.
        let mut left = (MAP_LINES - route.len() * 3 / 2).saturating_sub(marks::takes(board.nav_marks()));
        for nth in 0..=roads.len() {
            let (points, width, tone) = match roads.get(nth) {
                Some(road) => (&road.points[..], if road.kind == 0 { 2.2 } else if road.kind == 1 { 1.8 } else { 1.2 }, if road.kind <= 1 { 102 } else { luma::SUBTLE }),
                None => {
                    left = MAP_LINES;
                    (route, 3.0, luma::BRIGHT)
                }
            };
            // On the small map of the driving screen a town's smallest streets are only a haze.
            if nth < roads.len() && scale < 2.0 && roads.len() > 24 && roads[nth].kind == 3 {
                continue;
            }
            for pair in points.windows(2) {
                let part = inside(on_lens(pair[0], at, way, scale, c), on_lens(pair[1], at, way, scale, c), &panel);
                if let (Some((a, b)), 1..) = (part, left) {
                    left -= 1;
                    painter.stroke_line(a.0, a.1, b.0, b.1, width, tone == luma::BRIGHT, tone, 255);
                }
            }
        }
        if !points {
            painter.fill_circle(c.0, c.1, 7.0, 0, 255);
            painter.fill_circle(c.0, c.1, 5.0, luma::BRIGHT, 255);
            return;
        }
        painter.fill_poly(&[(c.0, c.1 - 10.0), (c.0 - 7.0, c.1 + 7.0), (c.0 + 7.0, c.1 + 7.0)], 0, 255);
        painter.fill_poly(&[(c.0, c.1 - 8.0), (c.0 - 5.0, c.1 + 5.0), (c.0 + 5.0, c.1 + 5.0)], luma::BRIGHT, 255);
    });
}

/// What the page shows. Without a map only in a car.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Look {
    #[default]
    Flat,
    /// The speed, the next turn and the bends ahead (see `hud`).
    Speed,
    /// The road ahead as from the car (see `road`).
    Road,
}

/// Where the wearer is, when there is a map to show.
fn shown(sys: &SystemSnapshot) -> Option<Pose> {
    let board = board();
    board.pose().filter(|_| sys.ble_connected && !board.nav_text().is_empty())
}

/// What turns the map.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// The way the head faces, when the compass can say (see `walking_arrow`).
    Compass,
    /// The way the phone goes.
    Course,
    /// Neither is known: north is up, and nothing points anywhere.
    North,
}

fn turned_by(sys: &SystemSnapshot, pose: &Pose) -> By {
    if sys.compass_true && sys.compass_deg.is_some() {
        By::Compass
    } else if (pose.cos, pose.sin) != (0, 0) {
        By::Course
    } else {
        By::North
    }
}

/// The way the map is to be turned, in degrees right of north. `None` when there is no map.
pub fn heading(sys: &SystemSnapshot) -> Option<f32> {
    let pose = shown(sys)?;
    Some(match turned_by(sys, &pose) {
        By::Compass => sys.compass_deg.map_or(0.0, f32::from),
        By::Course => pose.degrees(),
        By::North => 0.0,
    })
}

/// A mark of all that the page shows but the way it is turned; 0 when that is nothing. `None`
/// while the road lines are on their way: until the last has come they are of two maps.
pub fn mark(sys: &SystemSnapshot, look: Look) -> Option<u32> {
    let board = board();
    let map = look != Look::Speed;
    if sys.ble_connected && board.roads_coming() && map {
        return None;
    }
    if !sys.ble_connected || board.nav_text().is_empty() {
        return Some(0);
    }
    let mut mark = StateHasher::new();
    mark.write_str(board.nav_text());
    mark.write_bool(sys.night());
    mark.write_str(status());
    if !map {
        mark.write_str(board.nav_ahead());
        return Some((mark.finish() as u32).max(1));
    }
    mark.write_u32(board.pose().map_or(u32::MAX, |pose| (turned_by(sys, &pose) as u32) << 16 | u32::from(pose.at.0) << 8 | u32::from(pose.at.1)));
    if look == Look::Road {
        // It turns with the car, and not by degrees.
        mark.write_u32(board.pose().map_or(0, |pose| u32::from(pose.cos as u8) << 8 | u32::from(pose.sin as u8)));
    }
    mark.write_u32(board.roads_mark());
    mark.write_str(board.nav_marks());
    mark.write_u32(board.route().len() as u32);
    Some((mark.finish() as u32).max(1))
}

/// What the phone says is the matter, when it has no map to send.
pub fn problem(sys: &SystemSnapshot) -> Option<&'static str> {
    let board = board();
    if !sys.ble_connected || board.pose().is_some() {
        return None;
    }
    Some(part(1)).filter(|words| !words.is_empty())
}

/// What the phone says it is doing, for a few seconds.
pub fn status() -> &'static str {
    board().text(crate::FIELD_STATUS).unwrap_or("")
}

/// One of the parts of what the phone sends in words.
#[inline(never)]
pub(crate) fn part(nth: usize) -> &'static str {
    board().nav_text().split('\u{1f}').nth(nth).unwrap_or("")
}

/// How the wearer travels, as the phone says it: see [`io_local_bt::dashboard_wire::FIELD_NAV`].
pub fn travel() -> &'static str {
    part(if board().nav().is_empty() { 0 } else { 7 })
}

/// A route is under way.
pub fn routed() -> bool {
    !board().nav().is_empty()
}

/// One is, and its end has not been reached.
pub fn guides() -> bool {
    routed() && part(5) != "arrive"
}

/// Small words, as nearly all on these pages are.
#[inline(never)]
pub(crate) fn small<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, text: &str, x: f32, y: f32, tone: u8, align: TextAlign) {
    painter.draw_text(text, x, y, SMALL_SIZE, tone, 255, align);
}

/// The speed in a car, large, and its unit, ending at `x`. `travel` is `d` and the two of them.
#[inline(never)]
pub(crate) fn draw_speed<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, x: f32, y: f32, travel: &str, connected: bool) {
    let Some((speed, unit)) = travel.strip_prefix('d').and_then(|speed| speed.split_once(' ')) else { return };
    // Without the phone the last number is an old one.
    let speed = if connected { speed } else { "--" };
    // On a map the streets stop short of it.
    painter.fill_rect(RectF::from_min_max(x - 104.0, y - 16.0, x + 4.0, y + 16.0), 4.0, 0, 255);
    painter.draw_text(unit, x, y + 6.0, SMALL_SIZE, luma::TEXT, 255, TextAlign::Right);
    painter.draw_text(speed, x - painter.measure_text(unit, SMALL_SIZE).0 - 6.0, y, 34, luma::BRIGHT, 255, TextAlign::Right);
}

/// The page, turned `degrees`. False when there is no map, and nothing is drawn.
pub fn draw<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot, degrees: f32, look: Look, zoom: u8) -> bool {
    painter.with_opacity(dim(sys), |painter| draw_page(painter, sys, degrees, look, zoom))
}

#[inline(never)]
fn draw_page<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, sys: &SystemSnapshot, degrees: f32, look: Look, zoom: u8) -> bool {
    let mut clock = String::<8>::new();
    home::clock_now(sys, &mut clock);
    let travel = travel();
    let drives = travel.starts_with('d');
    // The foot: what the phone is doing, or what is left of the way.
    let foot = [status(), part(2), if look == Look::Speed { "Bends show on a route" } else { "No route yet" }].into_iter().find(|words| !words.is_empty()).unwrap_or("");
    if look == Look::Speed && drives && sys.ble_connected {
        crate::hud::draw(painter, &clock, foot);
        return true;
    }
    let Some(pose) = shown(sys) else { return false };
    small(painter, &clock, TEXT_X + TEXT_WIDTH, HEADER_Y, luma::DIM, TextAlign::Right);
    // Standing since the start, there is no way the car goes yet.
    let ahead = look == Look::Road && drives && (pose.cos, pose.sin) != (0, 0);
    let by = if ahead { By::Course } else { turned_by(sys, &pose) };
    // The street, or with a route what to do at the turn; and what is left of the way.
    let (title, left) = (part(1), part(2));
    let title = if title.is_empty() { "Map" } else { clip(title, TITLE_BYTES) };
    let mut x = TEXT_X;
    if !left.is_empty() {
        // How far it is to the turn.
        small(painter, part(0), x, HEADER_Y, luma::BRIGHT, TextAlign::Left);
        x += painter.measure_text(part(0), SMALL_SIZE).0 + 14.0;
    }
    small(painter, title, x, HEADER_Y, luma::BRIGHT, TextAlign::Left);
    small(painter, foot, TEXT_X, FOOTER_Y + 2.0, luma::DIM, TextAlign::Left);

    let panel = RectF::from_min_max(8.0, 28.0, 532.0, 180.0);
    // In a car what counts is ahead.
    let c = (270.0, if drives { 144.0 } else { 104.0 });
    let scale = SCALES[usize::from(zoom).min(ZOOMS - 1)];
    let (cos, sin) = (libm::cosf(degrees.to_radians()), libm::sinf(degrees.to_radians()));
    let eye = road::Eye::new(&pose, board().route(), zoom);
    if ahead {
        road::draw(painter, &panel, &eye, MAP_LINES);
    } else {
        draw_streets(painter, panel, c, pose.at, (cos, sin), scale, by != By::North);
    }
    let free = |x: f32, y: f32| {
        // Off the edge, the wearer, the arrow and the speed.
        panel.inset_uniform(11.0).contains(x, y)
            && ((x - c.0).abs() > 20.0 || (y - c.1).abs() > 20.0)
            && (left.is_empty() || x > 86.0 || y > 100.0)
            && (!drives || x < 410.0 || y < 134.0)
    };
    marks::draw(painter, board().nav_marks(), |point| if ahead { eye.point(point) } else { Some(on_lens(point, pose.at, (cos, sin), scale, c)) }, free);
    if !left.is_empty() {
        painter.fill_rect(RectF::from_min_max(12.0, 32.0, 76.0, 90.0), 6.0, 0, 255);
        turns::draw_turn(painter, 44.0, 61.0, 1.8, part(5), part(9), 1.0);
    }
    // How they travel, and what the map is turned by.
    let mut mode = String::<32>::new();
    let _ = mode.push_str(if drives { "Driving" } else { "Walking" });
    let _ = mode.push_str([" - compass", " - as you move", " - north up"][by as usize]);
    small(painter, &mode, TEXT_X + TEXT_WIDTH, FOOTER_Y + 2.0, luma::DIM, TextAlign::Right);
    draw_speed(painter, panel.x + panel.w - 10.0, 160.0, travel, true);
    if ahead {
        return true;
    }
    // Where north is, at the edge.
    let out = (250.0 / sin.abs().max(0.001)).min((if cos > 0.0 { c.1 - 40.0 } else { 168.0 - c.1 }) / cos.abs().max(0.001));
    small(painter, "N", c.0 - sin * out, c.1 - cos * out, luma::TEXT, TextAlign::Center);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_where_it_leaves_the_panel() {
        let panel = RectF::from_min_max(0.0, 0.0, 100.0, 50.0);
        assert_eq!(inside((10.0, 10.0), (90.0, 40.0), &panel), Some(((10.0, 10.0), (90.0, 40.0))));
        // Straight through, with both its ends far outside.
        assert_eq!(inside((-300.0, 25.0), (500.0, 25.0), &panel), Some(((0.0, 25.0), (100.0, 25.0))));
        assert_eq!(inside((50.0, 25.0), (50.0, 250.0), &panel), Some(((50.0, 25.0), (50.0, 50.0))));
        // Past a corner, beside it, and of no length.
        assert_eq!(inside((90.0, -30.0), (130.0, 10.0), &panel), None);
        assert_eq!(inside((-10.0, 10.0), (-10.0, 40.0), &panel), None);
        assert_eq!(inside((200.0, 10.0), (200.0, 10.0), &panel), None);
    }
}
