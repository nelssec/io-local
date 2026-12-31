//! The places the phone marks on the map of the Navigation page: petrol, a charger, a hospital, a
//! railway station. A few small signs drawn from lines, dimmer than the route.

use io_local_ui::{RectF, RenderBackend, StereoPainter, luma};

use crate::board::{MapPoint, hex};

/// The most that are drawn, and what they take of the lines of a frame then (see `map::MAP_LINES`).
const MOST: usize = 5;
const LINES: usize = 8;

/// How many lines fewer there are for the streets.
pub(crate) fn takes(marks: &str) -> usize {
    (marks.len() / 5).min(MOST) * LINES
}

type Lines = &'static [&'static [(i8, i8)]];

/// The lines of a sign, about its middle.
const fn sign(kind: u8) -> Lines {
    match kind {
        // A pump with its hose.
        b'f' => &[&[(-5, 6), (-5, -6), (2, -6), (2, 6), (-5, 6)], &[(-5, -1), (2, -1)], &[(2, 1), (5, 3), (5, -4)]],
        // A bolt.
        b'e' => &[&[(2, -7), (-4, 1), (4, 0), (-2, 7)]],
        // A cross.
        b'h' => &[&[(0, -6), (0, 6)], &[(-6, 0), (6, 0)]],
        // A train from the front, on its rails.
        b't' => &[&[(-4, 3), (-4, -6), (4, -6), (4, 3), (-4, 3)], &[(-4, -2), (4, -2)], &[(-3, 3), (-6, 7)], &[(3, 3), (6, 7)]],
        _ => &[],
    }
}

/// Draws them: `marks` as the phone sent them, `place` where a point of the map is on the lens, `free` whether a
/// sign has room there.
pub(crate) fn draw<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, marks: &str, place: impl Fn(MapPoint) -> Option<(f32, f32)>, free: impl Fn(f32, f32) -> bool) {
    let mut drawn = heapless::Vec::<(f32, f32), MOST>::new();
    for mark in marks.as_bytes().chunks_exact(5) {
        let (Some(east), Some(north)) = (hex(&mark[1..3]), hex(&mark[3..5])) else { continue };
        let Some((x, y)) = place((east, north)) else { continue };
        let lines = sign(mark[0]);
        // The nearest come first, and one that would lie on another is left out.
        if lines.is_empty() || !free(x, y) || drawn.iter().any(|at| (at.0 - x).abs() < 20.0 && (at.1 - y).abs() < 20.0) || drawn.push((x, y)).is_err() {
            continue;
        }
        painter.fill_rect(RectF::from_min_max(x - 9.0, y - 9.0, x + 9.0, y + 9.0), 4.0, 0, 255);
        for line in lines {
            for pair in line.windows(2) {
                let [a, b] = [pair[0], pair[1]].map(|at| (x + f32::from(at.0), y + f32::from(at.1)));
                painter.stroke_line(a.0, a.1, b.0, b.1, 1.6, false, luma::TEXT, 255);
            }
        }
    }
}
