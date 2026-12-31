//! The arrows for what to do at the next turn, drawn from lines.
//!
//! The phone names the turn in one of six words, which glasses with older firmware know, and more
//! exactly in the tenth part of [`crate::FIELD_NAV`]: `s` straight on; then with `l` or `r` after
//! it `t` a turn, `b` a slight one, `h` a sharp one, `u` back the way they came, `k` keep to that
//! side of a fork, `x` an exit or a ramp, `m` merge to that side; `a` arrive; and `o` a roundabout,
//! with the number of the exit (`0` not known) and the way out of it in eighths of a circle, to the right
//! from straight on.

use io_local_ui::{RenderBackend, StereoPainter, TextAlign, luma};

type Points = &'static [(i8, i8)];

/// The way to go, first to last, with a head at its end, and the road not taken, dim beside it.
/// Those to the right; to the left is the mirror image.
const fn shape(kind: u8) -> (Points, Points) {
    match kind {
        b't' => (&[(-6, 12), (-6, -4), (10, -4)], &[]),
        b'b' => (&[(-4, 12), (-4, 2), (7, -10)], &[]),
        b'h' => (&[(-7, 12), (-7, -10), (7, 4)], &[]),
        b'u' => (&[(-6, 12), (-6, -8), (6, -8), (6, 8)], &[]),
        b'k' => (&[(0, 12), (0, 3), (8, -10)], &[(0, 3), (-8, -10)]),
        b'x' => (&[(-6, 12), (-6, 4), (8, -6)], &[(-6, 0), (-6, -12)]),
        b'm' => (&[(-8, 12), (-8, 7), (2, -2), (2, -12)], &[(2, 12), (2, 2)]),
        _ => (&[(0, 12), (0, -11)], &[]),
    }
}

/// One line of the arrow, from its middle at `at`, `scale` times its size.
fn line<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, at: (f32, f32, f32), a: (f32, f32), b: (f32, f32), tone: u8) {
    let (x, y, scale) = at;
    painter.stroke_line(x + a.0 * scale, y + a.1 * scale, x + b.0 * scale, y + b.1 * scale, if scale > 1.5 { 4.0 } else { 3.0 }, true, tone, 255);
}

/// The two lines of a head at `b` for a line that came from `a`.
fn head<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, at: (f32, f32, f32), a: (f32, f32), b: (f32, f32), tone: u8) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let to = 6.0 / libm::sqrtf(dx * dx + dy * dy).max(0.1);
    let (dx, dy) = (dx * to, dy * to);
    for side in [-1.0, 1.0] {
        line(painter, at, b, (b.0 - dx - dy * side, b.1 - dy + dx * side), tone);
    }
}

/// The arrow for the turn ahead, its middle at `x`, `y`: 24 pixels high at a `scale` of 1. `swept`
/// (0 to 1) is how far along it the bright part reaches when a new turn has just come up; at rest it
/// is 1 and the whole arrow is bright.
pub fn draw_turn<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, x: f32, y: f32, scale: f32, turn: &str, exact: &str, swept: f32) {
    let at = (x, y, scale);
    let mut code = [b's', 0, 0];
    for (to, from) in code.iter_mut().zip(if exact.is_empty() {
        // An older Lens: only the word.
        match turn {
            "left" => "tl",
            "right" => "tr",
            "uturn" => "ul",
            "arrive" => "a",
            "roundabout" => "o00",
            _ => "s",
        }
    } else {
        exact
    }.bytes()) {
        *to = from;
    }
    let done = |part: usize, of: usize| if swept >= 1.0 || part as f32 / (of as f32) < swept { luma::BRIGHT } else { luma::DIM };
    match code[0] {
        b'a' => {
            painter.stroke_circle(x, y, 9.0 * scale, 3.0, luma::BRIGHT, 255);
            painter.fill_circle(x, y, 3.5 * scale, luma::BRIGHT, 255);
        }
        b'o' => {
            // The ring, the way in from below and the way out; the number of the exit inside it.
            painter.stroke_circle(x, y, 7.0 * scale, 2.0, luma::DIM, 255);
            line(painter, at, (0.0, 13.0), (0.0, 7.0), done(0, 2));
            let turned = f32::from(code[2].wrapping_sub(b'0') & 7) * core::f32::consts::FRAC_PI_4;
            let (sin, cos) = (libm::sinf(turned), libm::cosf(turned));
            let (from, to) = ((7.0 * sin, -7.0 * cos), (14.0 * sin, -14.0 * cos));
            line(painter, at, from, to, done(1, 2));
            // Out where it went in, the head would lie on the way in.
            if code[2] != b'4' {
                head(painter, at, from, to, done(1, 2));
            }
            if (b'1'..=b'9').contains(&code[1])
                && let Ok(number) = core::str::from_utf8(&code[1..2])
            {
                painter.draw_text(number, x, y, if scale > 1.5 { 19 } else { 13 }, luma::BRIGHT, 255, TextAlign::Center);
            }
        }
        kind => {
            let (way, other) = shape(kind);
            let side = if code[1] == b'l' { -1.0 } else { 1.0 };
            let on = |(x, y): (i8, i8)| (f32::from(x) * side, f32::from(y));
            for pair in other.windows(2) {
                line(painter, at, on(pair[0]), on(pair[1]), luma::DIM);
            }
            for (part, pair) in way.windows(2).enumerate() {
                line(painter, at, on(pair[0]), on(pair[1]), done(part, way.len()));
            }
            if let [.., a, b] = *way {
                head(painter, at, on(a), on(b), done(way.len() - 1, way.len()));
            }
        }
    }
}
