//! Steel from a rolling mill: one section, all along a member or a sheet. Its
//! voxels only tell where along it something is gone, and each of its strips
//! ends there with an edge of its own, so that a tear is ragged.
use super::*;

/// What of a section lies between two of its places. A bar fills its box.
type Section = &'static [[f32; 3]];
static BAR: [[f32; 3]; 2] = [[0., 0., 1.], [1., 0., 1.]];

/// Two strips that meet less steeply than this are one round face (cosine).
const ROUND: f32 = 0.7;

/// A flat strip of the outline, from one place on the section to another one.
struct Strip {
    ends: [[f32; 2]; 2],
    /// Which side of its box it is closest to.
    side: (usize, u8),
    /// Which way it looks at both ends.
    looks: [[f32; 2]; 2],
}

/// The outline of a section that measures so much (m).
fn outline(section: Section, size: [f32; 2]) -> Vec<Strip> {
    let mut out = Vec::new();
    let strip = |a: [f32; 2], b: [f32; 2], side: (usize, u8)| {
        let way = [0, 1].map(|k| (b[k] - a[k]) * size[k]);
        let far = way[0].hypot(way[1]);
        // The way out is to the right of it on the far side across x.
        let sign = if side.0 == usize::from(side.1 == 1) {
            -1.
        } else {
            1.
        };
        let look = [way[1] / far, -way[0] / far].map(|v| sign * v);
        Strip {
            ends: [a, b],
            side,
            looks: [look; 2],
        }
    };
    let flat = |out: &mut Vec<_>, y: f32, x: [f32; 2], side: u8| {
        if x[1] - x[0] > 1e-5 {
            out.push(strip([x[0], y], [x[1], y], (1, side)));
        }
    };
    let (first, last) = (section[0], section[section.len() - 1]);
    flat(&mut out, first[0], [first[1], first[2]], 0);
    flat(&mut out, last[0], [last[1], last[2]], 1);
    for band in section.windows(2) {
        let [[y, a, b], [z, c, d]] = [band[0], band[1]];
        if y == z {
            // What one of them has and the other one has not.
            for (own, other, side) in [([a, b], [c, d], 1), ([c, d], [a, b], 0)] {
                flat(&mut out, y, [own[0], own[1].min(other[0])], side);
                flat(&mut out, y, [own[0].max(other[1]), own[1]], side);
            }
            continue;
        }
        for (side, x, v) in [(0, a, c), (1, b, d)] {
            out.push(strip([x, y], [v, z], (0, side)));
        }
    }
    let looks: Vec<_> = out.iter().map(|s| (s.ends, s.looks[0])).collect();
    for strip in &mut out {
        let own = strip.looks[0];
        for (i, look) in strip.looks.iter_mut().enumerate() {
            let next = looks.iter().find(|(ends, look)| {
                ends[1 - i] == strip.ends[i] && look[0] * own[0] + look[1] * own[1] > ROUND
            });
            if let Some((_, next)) = next {
                let sum = [0, 1].map(|k| own[k] + next[k]);
                *look = sum.map(|v| v / sum[0].hypot(sum[1]));
            }
        }
    }
    out
}

/// An end of what is left of a column of voxels.
#[derive(Clone, Copy, PartialEq)]
struct End {
    at: u8,
    /// Broken off just now, and not long ago or never.
    new: bool,
    /// Where it is on both sides of its column: it meets that of the next one.
    meets: [f32; 2],
}

/// How far a tear strays from the edge of a voxel at most (voxels).
const TEAR: f32 = 0.24;

impl End {
    /// Where it is, some part across its column.
    fn on(&self, part: f32, whole: bool, key: u32) -> f32 {
        let at = f32::from(self.at);
        if whole {
            return at;
        }
        let (i, t) = if part < 0.5 {
            (0, part)
        } else {
            (1, 1. - part)
        };
        let stray = 2. * unit(key ^ (part * 64.) as u32 ^ u32::from(self.at) << 8) - 1.;
        at + (self.meets[i] - at) * (1. - 2. * t) + 2. * t.min(0.5) * TEAR * stray
    }
}

impl Skin {
    /// A member or a sheet, or what is left of it.
    pub(super) fn rolled(&mut self, plan: &Plan, piece: &Piece, dress: &Dress) {
        let seat = dress.seat;
        let long = seat.long();
        let axes = [(long + 1) % 3, (long + 2) % 3, long];
        let [_, wide, high] = axes.map(|k| usize::from(seat.grid[k]));
        let size = axes.map(|k| 1e-3 * f32::from(seat.size[k]));
        let key = hash32(u32::from(piece.seat) ^ 0x7c15);
        let section = match seat.form {
            Form::Rolled(section) => section,
            _ => &BAR,
        };
        let number = |column: usize, up: usize| {
            let mut v = [0; 3];
            (v[axes[1]], v[axes[2]]) = (column, up);
            let [w, d, _] = seat.grid.map(usize::from);
            v[0] + w * (v[1] + d * v[2])
        };
        let has = |cells: &Cells, column: usize, up: usize| cells.has(number(column, up));
        // What is left of each column, from end to end.
        let mut columns: Vec<Vec<[End; 2]>> = (0..wide)
            .map(|j| {
                let end = |at: usize, gone: usize| End {
                    at: at as u8,
                    new: gone < high && has(&seat.cells, j, gone),
                    meets: [at as f32; 2],
                };
                let mut runs = Vec::new();
                let mut from = None;
                for up in 0..=high {
                    let is = up < high && has(&piece.cells, j, up);
                    match (from, is) {
                        (None, true) => from = Some(end(up, up.wrapping_sub(1))),
                        (Some(start), false) => {
                            runs.push([start, end(up, up)]);
                            from = None;
                        }
                        _ => {}
                    }
                }
                runs
            })
            .collect();
        for j in 1..wide {
            let (left, right) = columns.split_at_mut(j);
            let (left, right) = (&mut left[j - 1], &mut right[0]);
            for i in 0..2 {
                for own in left.iter_mut() {
                    let near = |e: &&mut [End; 2]| e[i].at.abs_diff(own[i].at);
                    let Some(other) = right.iter_mut().min_by_key(near) else {
                        continue;
                    };
                    // It may meet another one already, and where the sheet ends
                    // whole nothing strays.
                    let free = other[i].meets[0] == f32::from(other[i].at)
                        && [own[i], other[i]]
                            .iter()
                            .all(|e| usize::from(e.at) % high != 0);
                    if other[i].at.abs_diff(own[i].at) == 1 && free {
                        let both = 0.5 * (f32::from(own[i].at) + f32::from(other[i].at));
                        (own[i].meets[1], other[i].meets[0]) = (both, both);
                    }
                }
            }
        }
        let on = |end: &End, column: usize, y: f32| {
            let whole = usize::from(end.at) % high == 0;
            end.on(y * wide as f32 - column as f32, whole, key)
        };
        let point = |[x, y]: [f32; 2], up: f32| {
            let mut at = [0.; 3];
            let grid = seat.grid.map(f32::from);
            at[axes[0]] = x * grid[axes[0]];
            at[axes[1]] = y * grid[axes[1]];
            at[axes[2]] = up;
            at
        };
        let way = |[x, y, z]: V3| {
            let mut way = [0.; 3];
            (way[axes[0]], way[axes[1]], way[axes[2]]) = (x, y, z);
            way
        };
        // Whether each side of its box is in a hall.
        let middle = {
            let i = piece.cells.iter().nth(piece.cells.count() / 2);
            seat.middle(i.unwrap_or(0))
        };
        let halls: [[bool; 2]; 3] = std::array::from_fn(|k| {
            [0., 1.].map(|side| {
                let mut out = [0.; 3];
                out[k] = 2. * side - 1.;
                dress.looks_in(plan, middle, way(out))
            })
        });
        // A corner on a face across one of its axes, that looks that way.
        let put = |skin: &mut Self,
                   (axis, side): (usize, u8),
                   at: V3,
                   look: V3,
                   fresh: f32,
                   torn: bool| {
            let inside = halls[axis][usize::from(side)];
            let face = (!torn).then_some(axes[axis]);
            let p = seat.point(at);
            let number = dress.corner(skin, inside, face, (at, p), fresh);
            let [x, y, up] = turned(dress.frame.turn, way(look));
            skin.normals.extend([x, up, y]);
            if !inside {
                skin.colors[4 * number as usize + 2] = up.max(0.);
            }
            number
        };
        // Places on a line up a sheet where something ends beside it.
        let beside = |column: Option<usize>, i: usize, ends: [f32; 2]| {
            let runs = column.and_then(|j| columns.get(j)).into_iter().flatten();
            let mut all: Vec<f32> = runs
                .flat_map(|r| r.iter().map(|e| e.meets[i]))
                .filter(|v| (ends[0] + 1e-4..ends[1] - 1e-4).contains(v))
                .collect();
            all.sort_by(f32::total_cmp);
            all.dedup();
            all
        };
        let column_of = |y: f32| ((y * wide as f32) as usize).min(wide - 1);
        for strip in &outline(section, [size[0], size[1]]) {
            let [a, b] = strip.ends;
            let j = column_of(0.5 * (a[1] + b[1]));
            let along = [0, 1].map(|k| (b[k] - a[k]) * size[k]);
            let far = strip.looks[0][0] * along[1] - strip.looks[0][1] * along[0] > 0.;
            for run in &columns[j] {
                let line = |skin: &mut Self, i: usize| {
                    let at = strip.ends[i];
                    let ends = [0, 1].map(|e| on(&run[e], j, at[1]));
                    // It lies between two columns, or on neither end of them.
                    let part = at[1] * wide as f32 - j as f32;
                    let mut ups = match part {
                        p if p < 1e-4 => beside(j.checked_sub(1), 1, ends),
                        p if p > 1. - 1e-4 => beside(Some(j + 1), 0, ends),
                        _ => Vec::new(),
                    };
                    ups.insert(0, ends[0]);
                    ups.push(ends[1]);
                    let count = ups.len();
                    let [x, y] = strip.looks[i];
                    let corners = ups.into_iter().enumerate().map(|(n, up)| {
                        let new = n == 0 && run[0].new || n + 1 == count && run[1].new;
                        let fresh = if new { 0.4 } else { 0. };
                        (
                            up,
                            put(skin, strip.side, point(at, up), [x, y, 0.], fresh, false),
                        )
                    });
                    corners.collect::<Vec<_>>()
                };
                let (left, right) = (line(self, 0), line(self, 1));
                self.lace(&left, &right, far);
            }
        }
        // Where it ends, up and down, and where a sheet is open to one side.
        for band in section.windows(2).filter(|w| w[0][0] < w[1][0]) {
            let [p, q] = [band[0], band[1]];
            let j = column_of(0.5 * (p[0] + q[0]));
            // Beside a step its edge has corners that the other one needs.
            let edge = |[y, from, to]: V3| {
                let steps = section
                    .iter()
                    .filter(|s| s[0] == y)
                    .flat_map(|s| [s[1], s[2]]);
                let mut all: Vec<f32> = steps
                    .filter(|x| (from..=to).contains(x))
                    .chain([from, to])
                    .collect();
                all.sort_by(f32::total_cmp);
                all.dedup();
                all.into_iter().map(move |x| [x, y])
            };
            for (run, side) in columns[j].iter().flat_map(|r| [(r, 0), (r, 1)]) {
                let end = &run[side];
                let cut = usize::from(end.at) % high != 0 || end.new;
                let look = [0., 0., 2. * side as f32 - 1.];
                let fresh = if end.new { 1. } else { 0. };
                let line = |skin: &mut Self, at: V3| -> Vec<(f32, u32)> {
                    let corners = edge(at).map(|p| {
                        let at = point(p, on(end, j, p[1]));
                        (p[0], put(skin, (2, side as u8), at, look, fresh, cut))
                    });
                    corners.collect()
                };
                let (near, away) = (line(self, p), line(self, q));
                self.lace(&near, &away, side == 0);
            }
        }
        for j in 1..wide {
            let y = j as f32 / wide as f32;
            let Some(&[_, from, to]) = section.iter().find(|s| (s[0] - y).abs() < 1e-4) else {
                continue;
            };
            let spans = [j - 1, j].map(|c| {
                let i = usize::from(c < j);
                let ends = columns[c]
                    .iter()
                    .map(move |r| [r[0].meets[i], r[1].meets[i]]);
                ends.collect::<Vec<_>>()
            });
            let mut ups: Vec<f32> = spans.iter().flatten().flatten().copied().collect();
            ups.sort_by(f32::total_cmp);
            ups.dedup();
            for up in ups.windows(2) {
                let middle = 0.5 * (up[0] + up[1]);
                let [left, right] = [0, 1].map(|i: usize| {
                    let within = |s: &[f32; 2]| (s[0]..s[1]).contains(&middle);
                    spans[i].iter().any(within)
                });
                if left == right {
                    continue;
                }
                let look = [0., if left { 1. } else { -1. }, 0.];
                let line = |skin: &mut Self, x: f32| {
                    let mut corner = |up: f32| {
                        let at = point([x, y], up);
                        (up, put(skin, (1, u8::from(left)), at, look, 0., true))
                    };
                    [corner(up[0]), corner(up[1])]
                };
                let (near, away) = (line(self, from), line(self, to));
                self.lace(&near, &away, !left);
            }
        }
    }

    /// Triangles between two lines of corners, each in order. Seen from outside
    /// they go the other way round where it is the `far` side.
    fn lace(&mut self, a: &[(f32, u32)], b: &[(f32, u32)], far: bool) {
        let (mut i, mut j) = (0, 0);
        while i + 1 < a.len() || j + 1 < b.len() {
            let next = |line: &[(f32, u32)], at: usize| line.get(at + 1).map(|n| n.0);
            let first = match (next(a, i), next(b, j)) {
                (Some(p), Some(q)) => p < q,
                (p, _) => p.is_some(),
            };
            let (p, q) = (a[i].1, b[j].1);
            let r = if first {
                i += 1;
                a[i].1
            } else {
                j += 1;
                b[j].1
            };
            self.indices.extend(if far { [p, r, q] } else { [p, q, r] });
        }
    }
}
