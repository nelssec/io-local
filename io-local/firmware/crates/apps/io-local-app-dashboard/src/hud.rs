//! The driving display of the Navigation page, without a map: the speed, the next turn and the
//! bends ahead. The phone finds the bends on the route and sends them in [`crate::FIELD_NAV_AHEAD`].

use io_local_ui::stroke::{draw_numerals, numeral_stroke};
use io_local_ui::{RenderBackend, StereoPainter, TextAlign, luma};

use crate::map::part;
use crate::{FOOTER_Y, HEADER_Y, SMALL_SIZE, TEXT_WIDTH, TEXT_X, board, turns};

/// As much of an instruction as has room beside the speed.
const WORDS_BYTES: usize = 34;

/// One, two or three marks as on a road sign, pointing the way of the bend.
fn chevrons<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, x: f32, y: f32, left: bool, count: u8) {
    let side = if left { -5.0 } else { 5.0 };
    for nth in 0..count {
        let x = x + f32::from(nth) * 11.0;
        for end in [-9.0, 9.0] {
            painter.stroke_line(x - side, y + end, x + side, y, 3.0, true, luma::BRIGHT, 255);
        }
    }
}

pub(crate) fn draw<B: RenderBackend>(painter: &mut StereoPainter<'_, B>, clock: &str, foot: &str) {
    painter.draw_text(clock, TEXT_X + TEXT_WIDTH, HEADER_Y, SMALL_SIZE, luma::DIM, 255, TextAlign::Right);
    let (speed, unit) = crate::map::travel().get(1..).and_then(|speed| speed.split_once(' ')).unwrap_or(("--", ""));
    draw_numerals(painter, speed, 186.0, 44.0, 84.0, numeral_stroke(84.0), luma::BRIGHT, TextAlign::Right);
    painter.draw_text(unit, 186.0, 146.0, SMALL_SIZE, luma::DIM, 255, TextAlign::Right);

    let route = !board().nav().is_empty();
    if route {
        turns::draw_turn(painter, 262.0, 66.0, 1.9, part(5), part(9), 1.0);
        painter.draw_text(part(0), 306.0, 56.0, 34, luma::BRIGHT, 255, TextAlign::Left);
        painter.draw_text(crate::board::clip(part(1), WORDS_BYTES), 306.0, 86.0, SMALL_SIZE, luma::TEXT, 255, TextAlign::Left);
    }
    // `r3 300 ft`: to the right, as sharp as they come, so far on. The nearest first.
    let mut y = 122.0;
    for bend in board().nav_ahead().split('\u{1f}').filter(|_| route) {
        let (Some((_, far)), [side, sharp, ..]) = (bend.split_once(' '), bend.as_bytes()) else { continue };
        let sharp = sharp.wrapping_sub(b'0').clamp(1, 3);
        chevrons(painter, 247.0, y, *side == b'l', sharp);
        painter.draw_text(far, 306.0, y, 19, luma::BRIGHT, 255, TextAlign::Left);
        let words = ["Bend", "Sharp bend", "Hairpin"][usize::from(sharp) - 1];
        painter.draw_text(words, 390.0, y, SMALL_SIZE, luma::TEXT, 255, TextAlign::Left);
        y += 30.0;
    }
    painter.draw_text(foot, TEXT_X, FOOTER_Y + 2.0, SMALL_SIZE, luma::DIM, 255, TextAlign::Left);
    painter.draw_text("Press: menu", TEXT_X + TEXT_WIDTH, FOOTER_Y + 2.0, SMALL_SIZE, luma::DIM, 255, TextAlign::Right);
}
