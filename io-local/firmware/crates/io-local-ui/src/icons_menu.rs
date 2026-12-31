//! Icons and marks of the app menu and the settings list: strokes on a 24-unit grid, drawn at
//! any size with a stroke width given in pixels. No bitmaps; a few hundred bytes of points.
//!
//! The paths of the first sixteen are those of the approved mock-ups (`kit.py`, `icon()`); the
//! rest (wake, hold, quiet, parallax, debug, about, roll back) are drawn to match them.

use crate::backend::{RenderBackend, StereoPainter};

/// What [`draw_menu_icon`] can draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuIcon {
    Dashboard,
    Todos,
    Live,
    Agents,
    Day,
    Navigation,
    /// A book. No entry of the menu; an app on the phone can have it (number 7, "reader").
    Reader,
    /// Lines of text, and a mark at the one to read.
    Teleprompter,
    Settings,
    Brightness,
    Focus,
    LookAround,
    Tap,
    Wake,
    Hold,
    Quiet,
    Parallax,
    Debug,
    About,
    RollBack,
    Motion,
    ChevronLeft,
    ChevronRight,
    Apps,
    Ask,
    Translate,
}

/// One stroke: a line through points, an arc (centre, radius, from and to in degrees, clockwise
/// from +x as the display sees it) or a filled dot.
#[derive(Clone, Copy)]
enum Op {
    L(&'static [(f32, f32)]),
    A(f32, f32, f32, f32, f32),
    D(f32, f32, f32),
}
use Op::{A, D, L};

const fn ops(icon: MenuIcon) -> &'static [Op] {
    match icon {
        // The horizon: the dashboard's rule with its now-marker.
        MenuIcon::Dashboard => &[
            L(&[(3.0, 15.0), (21.0, 15.0)]),
            L(&[(12.0, 15.0), (12.0, 7.0)]),
            L(&[(6.5, 15.0), (6.5, 18.0)]),
            L(&[(17.5, 15.0), (17.5, 18.0)]),
            D(12.0, 5.5, 1.6),
        ],
        MenuIcon::Todos => &[
            A(12.0, 12.0, 8.5, 0.0, 360.0),
            L(&[(8.0, 12.3), (11.0, 15.2), (16.2, 9.0)]),
        ],
        // What is being said: a microphone.
        MenuIcon::Live => &[
            A(12.0, 7.0, 3.0, 180.0, 360.0),
            A(12.0, 12.0, 3.0, 0.0, 180.0),
            L(&[(9.0, 7.0), (9.0, 12.0)]),
            L(&[(15.0, 7.0), (15.0, 12.0)]),
            A(12.0, 12.0, 6.5, 0.0, 180.0),
            L(&[(12.0, 18.5), (12.0, 21.5)]),
            L(&[(8.5, 21.5), (15.5, 21.5)]),
        ],
        // The six-ray spark of an answer.
        MenuIcon::Agents => &[
            L(&[(14.6, 13.5), (20.23, 16.75)]),
            L(&[(12.0, 15.0), (12.0, 21.5)]),
            L(&[(9.4, 13.5), (3.77, 16.75)]),
            L(&[(9.4, 10.5), (3.77, 7.25)]),
            L(&[(12.0, 9.0), (12.0, 2.5)]),
            L(&[(14.6, 10.5), (20.23, 7.25)]),
        ],
        // A calendar leaf.
        MenuIcon::Day => &[
            L(&[(6.0, 5.5), (18.0, 5.5)]),
            L(&[(6.0, 20.5), (18.0, 20.5)]),
            L(&[(3.5, 8.0), (3.5, 18.0)]),
            L(&[(20.5, 8.0), (20.5, 18.0)]),
            A(6.0, 8.0, 2.5, 180.0, 270.0),
            A(18.0, 8.0, 2.5, 270.0, 360.0),
            A(18.0, 18.0, 2.5, 0.0, 90.0),
            A(6.0, 18.0, 2.5, 90.0, 180.0),
            L(&[(3.5, 10.5), (20.5, 10.5)]),
            L(&[(8.0, 3.0), (8.0, 7.0)]),
            L(&[(16.0, 3.0), (16.0, 7.0)]),
        ],
        MenuIcon::Navigation => &[
            A(12.0, 12.0, 9.0, 0.0, 360.0),
            L(&[(15.5, 8.5), (10.5, 10.5), (8.5, 15.5), (13.5, 13.5), (15.5, 8.5)]),
        ],
        MenuIcon::Reader => &[
            L(&[(12.0, 6.5), (12.0, 19.5)]),
            L(&[(12.0, 6.5), (8.5, 5.0), (3.5, 5.0), (3.5, 18.0), (8.5, 18.0), (12.0, 19.5)]),
            L(&[(12.0, 6.5), (15.5, 5.0), (20.5, 5.0), (20.5, 18.0), (15.5, 18.0), (12.0, 19.5)]),
        ],
        // Three lines, the one to read the longest, with its mark.
        MenuIcon::Teleprompter => &[
            L(&[(9.5, 5.5), (18.5, 5.5)]),
            L(&[(9.5, 12.0), (21.0, 12.0)]),
            L(&[(9.5, 18.5), (16.0, 18.5)]),
            L(&[(3.0, 8.8), (6.2, 12.0), (3.0, 15.2)]),
        ],
        // Sliders, not a gear. The rules stop at the knobs: nothing can be wiped out here.
        MenuIcon::Settings => &[
            L(&[(3.5, 7.0), (12.4, 7.0)]),
            L(&[(17.6, 7.0), (20.5, 7.0)]),
            L(&[(3.5, 17.0), (5.9, 17.0)]),
            L(&[(11.1, 17.0), (20.5, 17.0)]),
            A(15.0, 7.0, 2.6, 0.0, 360.0),
            A(8.5, 17.0, 2.6, 0.0, 360.0),
        ],
        MenuIcon::Brightness => &[
            A(12.0, 12.0, 4.2, 0.0, 360.0),
            L(&[(19.4, 12.0), (22.0, 12.0)]),
            L(&[(17.23, 17.23), (19.07, 19.07)]),
            L(&[(12.0, 19.4), (12.0, 22.0)]),
            L(&[(6.77, 17.23), (4.93, 19.07)]),
            L(&[(4.6, 12.0), (2.0, 12.0)]),
            L(&[(6.77, 6.77), (4.93, 4.93)]),
            L(&[(12.0, 4.6), (12.0, 2.0)]),
            L(&[(17.23, 6.77), (19.07, 4.93)]),
        ],
        MenuIcon::Focus => &[A(12.0, 12.0, 8.5, 0.0, 360.0), A(12.0, 12.0, 3.2, 0.0, 360.0)],
        MenuIcon::LookAround => &[
            L(&[(8.0, 6.5), (2.5, 12.0), (8.0, 17.5)]),
            L(&[(16.0, 6.5), (21.5, 12.0), (16.0, 17.5)]),
            D(12.0, 12.0, 1.8),
        ],
        MenuIcon::Tap => &[
            D(12.0, 12.0, 2.2),
            A(12.0, 12.0, 6.0, -50.0, 50.0),
            A(12.0, 12.0, 6.0, 130.0, 230.0),
            A(12.0, 12.0, 10.0, -40.0, 40.0),
            A(12.0, 12.0, 10.0, 140.0, 220.0),
        ],
        // The head comes up over the horizon.
        MenuIcon::Wake => &[
            L(&[(5.5, 13.5), (12.0, 7.0), (18.5, 13.5)]),
            L(&[(4.0, 19.0), (20.0, 19.0)]),
        ],
        // The dwell ring, part full.
        MenuIcon::Hold => &[A(12.0, 12.0, 8.5, -90.0, 150.0), D(12.0, 12.0, 2.2)],
        MenuIcon::Quiet => &[A(12.0, 12.0, 8.5, 0.0, 360.0), L(&[(8.0, 12.0), (16.0, 12.0)])],
        // Two eyes' pictures, a little apart.
        MenuIcon::Parallax => &[A(9.0, 12.0, 5.5, 0.0, 360.0), A(15.0, 12.0, 5.5, 0.0, 360.0)],
        MenuIcon::Debug => &[L(&[
            (3.0, 12.0),
            (7.5, 12.0),
            (10.0, 6.0),
            (14.0, 18.0),
            (16.5, 12.0),
            (21.0, 12.0),
        ])],
        // Something on its way: a dot with three lines trailing it.
        MenuIcon::Motion => &[
            D(17.0, 12.0, 3.0),
            L(&[(4.0, 7.5), (11.0, 7.5)]),
            L(&[(3.0, 12.0), (10.0, 12.0)]),
            L(&[(4.0, 16.5), (11.0, 16.5)]),
        ],
        MenuIcon::About => &[
            A(12.0, 12.0, 8.5, 0.0, 360.0),
            L(&[(12.0, 11.5), (12.0, 16.5)]),
            D(12.0, 7.8, 1.3),
        ],
        MenuIcon::RollBack => &[
            A(12.0, 12.5, 7.5, -160.0, 110.0),
            L(&[(4.2, 4.6), (4.95, 9.9), (10.0, 8.4)]),
        ],
        MenuIcon::ChevronLeft => &[L(&[(14.5, 5.5), (8.0, 12.0), (14.5, 18.5)])],
        MenuIcon::ChevronRight => &[L(&[(9.5, 5.5), (16.0, 12.0), (9.5, 18.5)])],
        // Four tiles; one is round, so it is not taken for a table.
        MenuIcon::Apps => &[
            L(&[(4.0, 4.0), (10.0, 4.0), (10.0, 10.0), (4.0, 10.0), (4.0, 3.2)]),
            L(&[(4.0, 14.0), (10.0, 14.0), (10.0, 20.0), (4.0, 20.0), (4.0, 13.2)]),
            L(&[(14.0, 14.0), (20.0, 14.0), (20.0, 20.0), (14.0, 20.0), (14.0, 13.2)]),
            A(17.0, 7.0, 3.3, 0.0, 360.0),
        ],
        // A question in a speech bubble.
        MenuIcon::Ask => &[
            L(&[(6.0, 3.5), (18.0, 3.5)]),
            L(&[(20.5, 6.0), (20.5, 14.5)]),
            L(&[(18.0, 17.0), (11.5, 17.0), (7.5, 21.0), (7.5, 17.0), (6.0, 17.0)]),
            L(&[(3.5, 14.5), (3.5, 6.0)]),
            A(6.0, 6.0, 2.5, 180.0, 270.0),
            A(18.0, 6.0, 2.5, 270.0, 360.0),
            A(18.0, 14.5, 2.5, 0.0, 90.0),
            A(6.0, 14.5, 2.5, 90.0, 180.0),
            A(12.0, 8.4, 2.2, 180.0, 450.0),
            L(&[(12.0, 10.6), (12.0, 11.4)]),
            D(12.0, 14.0, 1.1),
        ],
        // A letter of each of two scripts.
        MenuIcon::Translate => &[
            L(&[(2.5, 5.5), (13.0, 5.5)]),
            L(&[(7.8, 2.8), (7.8, 5.5)]),
            L(&[(11.0, 5.5), (8.4, 10.0), (3.0, 14.0)]),
            L(&[(4.8, 5.5), (7.2, 10.0), (10.4, 12.6)]),
            L(&[(11.8, 21.0), (16.4, 10.5), (21.0, 21.0)]),
            L(&[(13.5, 17.2), (19.3, 17.2)]),
        ],
    }
}

const RAD: f32 = core::f32::consts::PI / 180.0;

/// Draw `icon` centred on `(cx, cy)`, `size` pixels across its 24-unit grid, in strokes
/// `stroke_w` pixels wide (never under 2: the panel has no 1-pixel lines).
#[allow(clippy::too_many_arguments)]
pub fn draw_menu_icon<B: RenderBackend>(
    p: &mut StereoPainter<'_, B>,
    icon: MenuIcon,
    cx: f32,
    cy: f32,
    size: f32,
    stroke_w: f32,
    luma: u8,
    alpha: u8,
) {
    let k = size / 24.0;
    let w = if stroke_w < 2.0 { 2.0 } else { stroke_w };
    let at = |u: f32, v: f32| (cx + (u - 12.0) * k, cy + (v - 12.0) * k);
    for op in ops(icon) {
        match *op {
            L(pts) => {
                let mut buf = [(0.0f32, 0.0f32); 6];
                let n = pts.len().min(buf.len());
                for (slot, &(u, v)) in buf.iter_mut().zip(pts) {
                    *slot = at(u, v);
                }
                if n == 2 {
                    p.stroke_line(buf[0].0, buf[0].1, buf[1].0, buf[1].1, w, true, luma, alpha);
                } else {
                    p.stroke_polyline(&buf[..n], w, false, luma, alpha);
                }
            }
            A(u, v, r, a0, a1) => {
                let (x, y) = at(u, v);
                if a1 - a0 >= 360.0 {
                    p.stroke_circle(x, y, r * k, w, luma, alpha);
                } else {
                    p.stroke_arc(x, y, r * k, a0 * RAD, (a1 - a0) * RAD, w, luma, alpha);
                }
            }
            D(u, v, r) => {
                let (x, y) = at(u, v);
                p.fill_circle(x, y, r * k, luma, alpha);
            }
        }
    }
}

/// The mark of what is chosen: four corner brackets round `(x0, y0)..(x1, y1)`, each with arms
/// `arm` long and a corner of radius `r`.
#[allow(clippy::too_many_arguments)]
pub fn draw_round_brackets<B: RenderBackend>(
    p: &mut StereoPainter<'_, B>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    arm: f32,
    r: f32,
    stroke_w: f32,
    luma: u8,
    alpha: u8,
) {
    // Corner, the way its arms run, and where its arc starts.
    let corners = [
        (x0, y0, 1.0, 1.0, 180.0),
        (x1, y0, -1.0, 1.0, 270.0),
        (x1, y1, -1.0, -1.0, 0.0),
        (x0, y1, 1.0, -1.0, 90.0),
    ];
    for (cx, cy, sx, sy, a) in corners {
        p.stroke_line(cx + sx * r, cy, cx + sx * arm, cy, stroke_w, true, luma, alpha);
        p.stroke_line(cx, cy + sy * r, cx, cy + sy * arm, stroke_w, true, luma, alpha);
        p.stroke_arc(cx + sx * r, cy + sy * r, r, a * RAD, 90.0 * RAD, stroke_w, luma, alpha);
    }
}

/// One stop of a rail: a ring with a dot for the chosen one, a dot for the others.
pub fn draw_rail_stop<B: RenderBackend>(
    p: &mut StereoPainter<'_, B>,
    x: f32,
    y: f32,
    chosen: bool,
    luma_chosen: u8,
    luma_other: u8,
) {
    if chosen {
        p.stroke_circle(x, y, 6.0, 2.0, luma_chosen, 255);
        p.fill_circle(x, y, 2.2, luma_chosen, 255);
    } else {
        p.fill_circle(x, y, 3.5, luma_other, 255);
    }
}
