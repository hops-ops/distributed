//! The bars in concrete, wherever it broke off them. They go on into whatever
//! they came out of, so that two parts that hang on each other seem to share
//! theirs.
use super::*;

/// How far a bar shows from what holds it at least and at most, how far from the
/// next piece of concrete it still runs to that one, and how far it goes in (m).
const BARE: [f32; 2] = [0.18, 0.55];
const SPAN: f32 = 0.9;
const INTO: f32 = 0.05;
/// How far a bar that nothing holds at its end strays from its line, next to how
/// long it is, and one between two ends.
const BENT: f32 = 0.45;
const SAG: f32 = 0.05;
/// Flat strips around it, and along each bare part.
const AROUND: usize = 5;
const ALONG: usize = 5;
/// Paint of a ribbed bar, for the shader.
const RIBBED: u8 = 5;

impl Skin {
    pub(super) fn bars(&mut self, plan: &Plan, piece: &Piece) {
        let mut dress = Dress::of(plan, piece, false, &[]);
        dress.code = f32::from(Material::Steel as u8) + 32. * f32::from(RIBBED);
        let seat = dress.seat;
        for rod in seat.rods() {
            let (long, count) = (rod.along, seat.grid[rod.along]);
            let cell = seat.cell()[long];
            let has = |v: u8| {
                let mut voxel = rod.at;
                voxel[long] = v;
                piece.cells.has(seat.index(voxel))
            };
            let mut from = 0;
            while from < count {
                if has(from) {
                    from += 1;
                    continue;
                }
                let to = (from..count).find(|&v| has(v)).unwrap_or(count);
                let ends = [from > 0, to < count];
                let [a, b] = [from, to].map(|v| f32::from(v) * cell);
                let key = hash32(
                    u32::from(piece.seat) << 16
                        | u32::from(rod.at[0]) << 10
                        | u32::from(rod.at[1]) << 5
                        | u32::from(rod.at[2]) ^ u32::from(from) << 24 ^ (long as u32) << 30,
                );
                let radius = (rod.area / std::f32::consts::PI).sqrt();
                let mut bar = |ends: [f32; 2], bend: f32, key: u32| {
                    self.bar(plan, &dress, (rod.at, long), ends, (bend, key), radius);
                };
                if ends == [true; 2] && b - a < SPAN {
                    bar([a - INTO, b + INTO], 0., key);
                } else {
                    let far = |k: u32| BARE[0] + (BARE[1] - BARE[0]) * unit(hash32(key ^ k));
                    let far = [far(1), far(2)].map(|v| v.min(b - a - 0.03));
                    if ends[0] {
                        bar([a - INTO, a + far[0]], BENT, hash32(key ^ 3));
                    }
                    if ends[1] {
                        bar([b + INTO, b - far[1]], BENT, hash32(key ^ 4));
                    }
                }
                from = to;
            }
        }
    }

    /// A bar along one axis from one place to another one (m from the end of the
    /// piece). With a `bend` its far end strays, without one its middle does.
    fn bar(
        &mut self,
        plan: &Plan,
        dress: &Dress,
        (at, long): ([u8; 3], usize),
        [from, to]: [f32; 2],
        (bend, key): (f32, u32),
        radius: f32,
    ) {
        let (u, v) = ((long + 1) % 3, (long + 2) % 3);
        let all = to - from;
        let turn = unit(key) * std::f32::consts::TAU;
        let stray = all.abs() * (0.3 + 0.7 * unit(hash32(key ^ 9)));
        let middle = dress.seat.point(at.map(|v| f32::from(v) + 0.5));
        let start = 1e-3 * f32::from(dress.seat.at[long]);
        let on = |t: f32| -> V3 {
            let off = if bend > 0. {
                bend * t.powi(2)
            } else {
                SAG * 4. * t * (1. - t)
            };
            let mut p = middle;
            p[long] = start + from + all * t;
            p[u] += off * stray * turn.cos();
            p[v] += off * stray * turn.sin();
            p
        };
        let inside = dress.looks_in(plan, on(0.5), [0.; 3]);
        let mut rings: Vec<[u32; AROUND]> = Vec::new();
        for i in 0..=ALONG {
            let t = i as f32 / ALONG as f32;
            let [p, q] = [t - 0.05, t + 0.05].map(on);
            let way = norm(std::array::from_fn(|k| q[k] - p[k]));
            let mut side = [0.; 3];
            side[u] = 1.;
            let up = norm(cross(way, side));
            let side = cross(up, way);
            rings.push(std::array::from_fn(|j| {
                let (s, c) = (j as f32 / AROUND as f32 * std::f32::consts::TAU).sin_cos();
                let out: V3 = std::array::from_fn(|k| c * side[k] + s * up[k]);
                let middle = on(t);
                let p = std::array::from_fn(|k| middle[k] + radius * out[k]);
                let number = dress.corner(self, inside, None, ([0.; 3], p), 0.);
                let [x, y, up] = turned(dress.frame.turn, out);
                self.normals.extend([x, up, y]);
                if !inside {
                    self.colors[4 * number as usize + 2] = up.max(0.);
                }
                number
            }));
        }
        for pair in rings.windows(2) {
            for j in 0..AROUND {
                let next = (j + 1) % AROUND;
                let [a, b, c, d] = [pair[0][j], pair[0][next], pair[1][j], pair[1][next]];
                self.indices.extend([a, c, b, b, c, d]);
            }
        }
        self.fan(&rings[0], false);
        self.fan(&rings[ALONG], true);
    }
}
