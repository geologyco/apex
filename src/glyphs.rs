//! Apex's own line icons, for rows that stand for no app: drawn here, so they
//! are the same on every system and need no files. Each is only worked out
//! once a row that has it comes on screen.

use crate::plugin::Stock;

/// Side of a glyph in pixels: twice the size it is drawn at, for sharp edges
/// on scaled displays.
pub const PX: u32 = 52;

/// How thick the lines are, on the square of 24 the shapes are given on.
const WIDTH: f32 = 1.6;

/// A gray that shows on light and dark alike.
const GRAY: [f32; 3] = [152.0, 142.0, 142.0];

enum Stroke {
    /// Through these points. A single one makes a dot.
    Line(&'static [(f32, f32)]),
    /// Part of an ellipse: its centre, its radii, and from where to where, in
    /// turns, clockwise from the right.
    Arc((f32, f32), (f32, f32), f32, f32),
}
use Stroke::{Arc, Line};

fn strokes(which: Stock) -> &'static [Stroke] {
    match which {
        Stock::Application => &[Line(&[
            (5.0, 5.0),
            (19.0, 5.0),
            (19.0, 19.0),
            (5.0, 19.0),
            (5.0, 5.0),
        ])],
        Stock::Folder => &[Line(&[
            (3.0, 6.5),
            (9.0, 6.5),
            (11.0, 9.0),
            (21.0, 9.0),
            (21.0, 19.0),
            (3.0, 19.0),
            (3.0, 6.5),
        ])],
        Stock::Internet => &[
            Arc((12.0, 12.0), (8.5, 8.5), 0.0, 1.0),
            Arc((12.0, 12.0), (4.2, 8.5), 0.0, 1.0),
            Line(&[(3.5, 12.0), (20.5, 12.0)]),
        ],
        Stock::Script => &[
            Line(&[
                (3.5, 5.0),
                (20.5, 5.0),
                (20.5, 19.0),
                (3.5, 19.0),
                (3.5, 5.0),
            ]),
            Line(&[(7.0, 9.5), (10.0, 12.0), (7.0, 14.5)]),
            Line(&[(12.5, 15.0), (16.5, 15.0)]),
        ],
        Stock::List => &[
            Line(&[(4.5, 6.5)]),
            Line(&[(9.0, 6.5), (20.0, 6.5)]),
            Line(&[(4.5, 12.0)]),
            Line(&[(9.0, 12.0), (20.0, 12.0)]),
            Line(&[(4.5, 17.5)]),
            Line(&[(9.0, 17.5), (20.0, 17.5)]),
        ],
        Stock::Calculator => &[
            Line(&[
                (5.0, 3.5),
                (19.0, 3.5),
                (19.0, 20.5),
                (5.0, 20.5),
                (5.0, 3.5),
            ]),
            Line(&[(8.5, 7.5), (15.5, 7.5)]),
            Line(&[(8.5, 12.3)]),
            Line(&[(12.0, 12.3)]),
            Line(&[(15.5, 12.3)]),
            Line(&[(8.5, 16.5)]),
            Line(&[(12.0, 16.5)]),
            Line(&[(15.5, 16.5)]),
        ],
        Stock::Windows => &[
            Line(&[
                (3.5, 8.5),
                (15.5, 8.5),
                (15.5, 19.5),
                (3.5, 19.5),
                (3.5, 8.5),
            ]),
            Line(&[
                (8.0, 8.5),
                (8.0, 4.5),
                (20.5, 4.5),
                (20.5, 15.5),
                (15.5, 15.5),
            ]),
        ],
        Stock::Clipboard => &[
            Line(&[
                (8.5, 5.0),
                (5.0, 5.0),
                (5.0, 20.5),
                (19.0, 20.5),
                (19.0, 5.0),
                (15.5, 5.0),
            ]),
            Line(&[(8.5, 3.5), (15.5, 3.5), (15.5, 7.0), (8.5, 7.0), (8.5, 3.5)]),
            Line(&[(8.5, 12.0), (15.5, 12.0)]),
            Line(&[(8.5, 16.0), (13.0, 16.0)]),
        ],
        Stock::Settings => &[
            Line(&[(4.0, 8.0), (6.5, 8.0)]),
            Arc((9.0, 8.0), (2.5, 2.5), 0.0, 1.0),
            Line(&[(11.5, 8.0), (20.0, 8.0)]),
            Line(&[(4.0, 16.0), (12.5, 16.0)]),
            Arc((15.0, 16.0), (2.5, 2.5), 0.0, 1.0),
            Line(&[(17.5, 16.0), (20.0, 16.0)]),
        ],
        Stock::Lock => &[
            Line(&[
                (5.5, 11.0),
                (18.5, 11.0),
                (18.5, 20.0),
                (5.5, 20.0),
                (5.5, 11.0),
            ]),
            Line(&[(8.0, 11.0), (8.0, 8.0)]),
            Arc((12.0, 8.0), (4.0, 4.0), 0.5, 1.0),
            Line(&[(16.0, 8.0), (16.0, 11.0)]),
        ],
        Stock::Sleep => &[
            Arc((12.0, 12.0), (8.5, 8.5), 0.013, 0.737),
            Arc((15.5, 8.5), (6.5, 6.5), 0.111, 0.639),
        ],
        Stock::LogOut => &[
            Line(&[(13.0, 4.0), (5.0, 4.0), (5.0, 20.0), (13.0, 20.0)]),
            Line(&[(10.0, 12.0), (20.0, 12.0)]),
            Line(&[(16.5, 8.5), (20.0, 12.0), (16.5, 15.5)]),
        ],
        Stock::Restart => &[
            Arc((12.0, 12.5), (7.5, 7.5), 0.0, 0.8),
            Line(&[(11.0, 2.6), (14.3, 5.4), (11.4, 8.6)]),
        ],
        Stock::Power => &[
            Arc((12.0, 13.0), (7.5, 7.5), 0.85, 1.65),
            Line(&[(12.0, 3.5), (12.0, 12.0)]),
        ],
        Stock::Trash => &[
            Line(&[(4.0, 7.0), (20.0, 7.0)]),
            Line(&[(6.0, 7.0), (7.0, 20.5), (17.0, 20.5), (18.0, 7.0)]),
            Line(&[(9.0, 7.0), (9.0, 3.5), (15.0, 3.5), (15.0, 7.0)]),
        ],
    }
}

/// The pixels of a glyph, premultiplied BGRA and [`PX`] a side.
pub fn bgra(which: Stock) -> Vec<u8> {
    const SCALE: f32 = PX as f32 / 24.0;
    let mut lines: Vec<[(f32, f32); 2]> = Vec::new();
    for stroke in strokes(which) {
        match stroke {
            Line([dot]) => lines.push([*dot, *dot]),
            Line(points) => lines.extend(points.windows(2).map(|p| [p[0], p[1]])),
            Arc(centre, radii, from, to) => {
                let at = |i: u32| {
                    let turn = from + (to - from) * i as f32 / 32.0;
                    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
                    (centre.0 + radii.0 * cos, centre.1 + radii.1 * sin)
                };
                lines.extend((0..32).map(|i| [at(i), at(i + 1)]));
            }
        }
    }
    (0..PX * PX)
        .flat_map(|i| {
            let at = |i: u32| (i as f32 + 0.5) / SCALE;
            let (x, y) = (at(i % PX), at(i / PX));
            let off = lines.iter().map(|line| distance(x, y, line));
            let off = off.fold(f32::MAX, f32::min);
            // The pixel an edge runs through is part covered.
            let alpha = ((WIDTH / 2.0 - off) * SCALE + 0.5).clamp(0.0, 1.0);
            let [b, g, r] = GRAY.map(|c| (c * alpha) as u8);
            [b, g, r, (255.0 * alpha) as u8]
        })
        .collect()
}

/// How far a point is from a line between two others.
fn distance(x: f32, y: f32, &[a, b]: &[(f32, f32); 2]) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 {
        0.0
    } else {
        (((x - a.0) * dx + (y - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    (x - a.0 - along * dx).hypot(y - a.1 - along * dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glyph_is_lines_on_nothing() {
        let folder = bgra(Stock::Folder);
        assert_eq!(folder.len(), (PX * PX * 4) as usize);
        let alpha = |x: u32, y: u32| folder[((y * PX + x) * 4 + 3) as usize];
        // Its left edge, at 3 of 24; its middle and its corner are clear.
        assert_eq!(alpha(PX / 8, PX / 2), 255);
        assert_eq!(alpha(PX / 2, PX * 7 / 12), 0);
        assert_eq!(alpha(0, 0), 0);
        // Premultiplied: no colour is brighter than its alpha.
        assert!(folder.chunks(4).all(|p| p[..3].iter().all(|c| *c <= p[3])));
    }
}
