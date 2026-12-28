//! Doors and windows.
use super::rubble::{on_wall, Opening};
use super::*;
use Material::{Glass, Iron, Oak, Pine};

/// How thick the timbers of a frame are, and how deep in a wall of stone.
const WIDE: i16 = 60;
pub const DEEP: i16 = 80;
const BAR: i16 = 24;
const PANE: i16 = 5;

/// The walls that something is set in: their outer length and depth, how thick
/// they are, and how deep the frames in them are (mm).
#[derive(Clone, Copy)]
pub struct Place {
    pub size: [i16; 2],
    pub thick: i16,
    pub deep: i16,
}

impl Yard {
    /// A frame with four panes.
    pub fn window(&mut self, place: Place, opening: &Opening) {
        let [along, up] = [opening.along, opening.up].map(|v| v.map(|v| v * MM));
        let deep = (place.thick / 2 - 20).min(place.thick - place.deep);
        let mut put = |a: Span, d: Span, z: Span, what| {
            let d = d.map(|d| deep + d);
            *self.put(0, on_wall(place.size, opening.wall, a, d, z), what)
        };
        let (wide, thick) = (WIDE, place.deep);
        let [a, b] = [along[0] + wide, along[1] - wide];
        let [c, d] = [up[0] + wide, up[1] - wide];
        for a in [[along[0], a], [b, along[1]]] {
            put(a, [0, thick], up, Oak);
        }
        for z in [[up[0], c], [d, up[1]]] {
            put([a, b], [0, thick], z, Oak);
        }
        let [m, n] = [(a + b) / 2, (c + d) / 2].map(|v| [v - BAR / 2, v + BAR / 2]);
        let bar = [thick / 2 - 20, thick / 2 + 20];
        put(m, bar, [c, d], Pine);
        let glass = [thick / 2 - PANE / 2, thick / 2 - PANE / 2 + PANE];
        for a in [[a, m[0]], [m[1], b]] {
            put(a, bar, n, Pine);
            for z in [[c, n[0]], [n[1], d]] {
                put(a, glass, z, Glass);
            }
        }
    }

    /// A frame, and in it a door of planks that stands open to the inside.
    pub fn door(&mut self, place: Place, opening: &Opening) {
        let [along, up] = [opening.along, opening.up].map(|v| v.map(|v| v * MM));
        let up = [FLOOR * MM, up[1]];
        let mut put = |a: Span, d: Span, z: Span, what| {
            *self.put(0, on_wall(place.size, opening.wall, a, d, z), what)
        };
        let wide = WIDE;
        let deep = [place.thick - place.deep, place.thick];
        let [a, b] = [along[0] + wide, along[1] - wide];
        for a in [[along[0], a], [b, along[1]]] {
            put(a, deep, up, Oak);
        }
        let head = up[1] - wide;
        put([a, b], deep, [head, up[1]], Oak);
        // The planks, and what they are nailed to. It hangs on the left.
        let leaf = b - a;
        let side = [along[0] + 10, along[0] + 38];
        let (foot, from) = (up[0] + 12, place.thick);
        const PLANKS: i16 = 5;
        let plank = |i: i16| from + i * leaf / PLANKS;
        for i in 0..PLANKS {
            put(side, [plank(i), plank(i + 1)], [foot, head - 6], Pine);
        }
        for low in [foot + 180, foot + 800, head - 320] {
            let ledge = [side[1], side[1] + 26];
            put(ledge, [from + 20, from + leaf - 20], [low, low + 120], Pine);
        }
        for low in [foot + 215, head - 285] {
            let strap = [side[0] - 5, side[0]];
            put(strap, [from, from + leaf - 160], [low, low + 45], Iron);
        }
    }
}
