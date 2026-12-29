//! The snow that wind has heaped against what stands in it: walls, posts and stems. It is
//! highest where it leans on one and runs out over a metre or so, further on the side
//! away from the wind.
use super::blanket::{self, Blanket, Field};
use distributed_game_world::architecture::{Mesh, Surface};
use distributed_game_world::masonry::V3;
use game_sim::{
    grid,
    mobpit::{PitRoomContext, ROOM_SIZE},
};
use std::collections::{BTreeMap, VecDeque};

/// What is no higher than this stands in no bank, and none gets as high (m).
const SHIN: f32 = 0.5;
const HIGH: f32 = 0.44;
/// How far it runs out where nothing makes it longer or shorter (m).
const WIDE: f32 = 1.1;
/// It begins so far below the ground, to come out of it with no edge (m).
const DEEP: f32 = 0.025;
/// How much a corner rises where its lift is 1 and all is white (`thick` in blanket.wgsl).
const THICK: f32 = 0.13;
/// Where most of the snow comes from is behind it.
const LEE: [f32; 2] = [0.8, 0.6];
/// Edge of a cell. In the middle of each is a corner of the snow (m).
const CELL: f32 = 2. * blanket::CELL;
const SIDE: usize = blanket::SIDE / 2;
/// It is blown less than so many cells in below a roof.
const UNDER: u8 = 4;

fn cell_at(at: [f32; 2]) -> Option<u32> {
    let [x, y] = at.map(|v| ((v - blanket::place(0, 0.)) / CELL).floor());
    let inside = |v: f32| (0. ..SIDE as f32).contains(&v);
    (inside(x) && inside(y)).then_some(y as u32 * SIDE as u32 + x as u32)
}

fn middle(cell: usize) -> [f32; 2] {
    [cell % SIDE, cell / SIDE].map(|v| blanket::place(2 * v as isize, 1.))
}

/// The cells in which faces come through a level so far above the ground.
pub(crate) fn feet(
    faces: impl IntoIterator<Item = [V3; 3]>,
    ground: impl Fn(f32, f32) -> f32,
) -> Vec<u32> {
    let mut out = Vec::new();
    let mut open: Vec<_> = faces.into_iter().collect();
    while let Some(face) = open.pop() {
        let over = face.map(|[x, high, y]| high - ground(x, y) - SHIN);
        let sides = [0, 1, 2].map(|i| {
            let [a, b] = [face[i], face[(i + 1) % 3]];
            (a[0] - b[0]).hypot(a[2] - b[2])
        });
        let long = (0..3).max_by(|&i, &j| sides[i].total_cmp(&sides[j]));
        let long = long.expect("three sides");
        // The ground is nowhere steep enough to reach one that is higher than it is long.
        if over.iter().all(|v| *v > sides[long]) || over.iter().all(|v| *v < -sides[long]) {
            continue;
        }
        if sides[long] > 1. {
            let [a, b, c] = [0, 1, 2].map(|k| face[(long + k) % 3]);
            let half = [0, 1, 2].map(|k| 0.5 * (a[k] + b[k]));
            open.extend([[a, half, c], [half, b, c]]);
            continue;
        }
        let ends = (0..3).filter_map(|i| {
            let j = (i + 1) % 3;
            ((over[i] < 0.) != (over[j] < 0.)).then(|| {
                let part = over[i] / (over[i] - over[j]);
                [0, 2].map(|k| face[i][k] + part * (face[j][k] - face[i][k]))
            })
        });
        let ends: Vec<[f32; 2]> = ends.collect();
        let &[a, b] = &ends[..] else { continue };
        let steps = ((a[0] - b[0]).hypot(a[1] - b[1]) / (0.4 * CELL)).ceil();
        out.extend((0..=steps as usize).filter_map(|i| {
            let part = i as f32 / steps.max(1.);
            cell_at([0, 1].map(|k| a[k] + part * (b[k] - a[k])))
        }));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Those of a mesh, but not where a fire melts the snow.
pub(crate) fn of_mesh(mesh: &Mesh, ground: impl Fn(f32, f32) -> f32) -> Vec<u32> {
    let points = mesh.positions.as_chunks::<3>().0;
    let faces = mesh.indices.as_chunks::<3>().0.iter().filter(|corners| {
        let of = mesh.materials[corners[0] as usize];
        !matches!(of, Surface::Foliage | Surface::Fabric | Surface::Cut)
    });
    let faces = faces.map(|corners| corners.map(|i| points[i as usize]));
    let mut out = feet(faces, &ground);
    out.retain(|&cell| {
        let [x, y] = middle(cell as usize);
        mesh.hearths.iter().all(|fire| {
            let [u, high, v] = fire.origin;
            high > ground(u, v) + 0.8 || (x - u).hypot(y - v) > 2.5 * fire.radius
        })
    });
    out
}

/// Those of a stem.
pub(crate) fn of_stem(center: [f32; 2], radius: f32) -> impl Iterator<Item = u32> {
    let count = (radius * std::f32::consts::TAU / (0.4 * CELL)).ceil() as usize;
    (0..count).filter_map(move |i| {
        let (sin, cos) = (i as f32 / count as f32 * std::f32::consts::TAU).sin_cos();
        cell_at([center[0] + radius * cos, center[1] + radius * sin])
    })
}

/// What leans on those `feet`. The `ground` tells how high it is and how much of the snow
/// there stays.
pub(crate) fn against(
    feet: &[u32],
    field: &Field,
    ctx: &PitRoomContext,
    ground: impl Fn([f32; 2]) -> Option<(f32, f32)>,
) -> Blanket {
    // The closest foot to each cell around them.
    let mut near: Vec<Option<u32>> = vec![None; SIDE * SIDE];
    let mut next = VecDeque::new();
    for &foot in feet {
        near[foot as usize] = Some(foot);
        next.push_back(foot as usize);
    }
    let away = |cell: usize, foot: u32| {
        let [a, b] = [middle(cell), middle(foot as usize)];
        [a[0] - b[0], a[1] - b[1]]
    };
    let far = |cell: usize, foot: u32| away(cell, foot).map(|v| v * v).iter().sum::<f32>();
    let around = |cell: usize| {
        let [x, y] = [cell % SIDE, cell / SIDE];
        let row = |v: usize| v.saturating_sub(1)..(v + 2).min(SIDE);
        row(y).flat_map(move |v| row(x).map(move |u| v * SIDE + u))
    };
    while let Some(cell) = next.pop_front() {
        let Some(foot) = near[cell] else { continue };
        for beside in around(cell) {
            let new = far(beside, foot);
            if new < (1.6 * WIDE).powi(2)
                && near[beside].is_none_or(|old| new < far(beside, old) - 1e-4)
            {
                near[beside] = Some(foot);
                next.push_back(beside);
            }
        }
    }

    // How high the snow lies on and what is over it.
    let over = |cell: usize| {
        let at = middle(cell);
        let (high, stays) = ground(at)?;
        let top = field.at([cell % SIDE, cell / SIDE].map(|v| 2 * v as isize));
        let top = top.map_or(high, |top| top.high(at));
        let roofed = top > high + SHIN;
        Some((if roofed { high } else { high.max(top) }, stays, roofed))
    };
    let ground: Vec<_> = (0..SIDE * SIDE)
        .map(|cell| near[cell].and_then(|_| over(cell)))
        .collect();
    // How many cells it has to come in below a roof. None goes through a wall.
    let mut under = vec![UNDER; SIDE * SIDE];
    let is_foot = |cell: usize| near[cell] == Some(cell as u32);
    for (cell, _) in (ground.iter().enumerate()).filter(|(_, g)| matches!(g, Some((.., false)))) {
        under[cell] = 0;
        next.push_back(cell);
    }
    while let Some(cell) = next.pop_front() {
        let steps = under[cell] + 1;
        if is_foot(cell) {
            continue;
        }
        let [x, y] = [cell % SIDE, cell / SIDE];
        let left = x.checked_sub(1).map(|u| (u, y));
        let below = y.checked_sub(1).map(|v| (x, v));
        for (u, v) in [left, below, Some((x + 1, y)), Some((x, y + 1))]
            .into_iter()
            .flatten()
        {
            if u < SIDE && v < SIDE && steps < under[v * SIDE + u] {
                under[v * SIDE + u] = steps;
                next.push_back(v * SIDE + u);
            }
        }
    }

    // Only what is long enough holds much.
    let mut crowd: BTreeMap<u32, f32> = BTreeMap::new();
    let mut holds = |foot: u32| {
        *crowd.entry(foot).or_insert_with(|| {
            let [x, y] = [foot as usize % SIDE, foot as usize / SIDE];
            let row = |v: usize| v.saturating_sub(2)..(v + 3).min(SIDE);
            let those = row(y).flat_map(|v| row(x).map(move |u| v * SIDE + u));
            (those.filter(|&cell| is_foot(cell)).count() as f32 / 5.).min(1.)
        })
    };
    // It runs on from room to room.
    let noise = |salt, at: [f32; 2], wide| {
        let [x, y] = [(ctx.x, at[0]), (ctx.y, at[1])].map(|(room, at)| {
            let from = room * ROOM_SIZE as i32;
            let on = from.rem_euclid(grid::CELL as i32) as f32 + at;
            let cells = (on / grid::CELL).floor();
            let cell = from.div_euclid(grid::CELL as i32) + cells as i32;
            (cell, on - cells * grid::CELL)
        });
        grid::noise(ctx.seed, salt, (x.0, y.0), (x.1, y.1), wide)
    };
    let high = |cell: usize| {
        let (Some(foot), Some((_, stays, _))) = (near[cell], ground[cell]) else {
            return 0.;
        };
        let [x, y] = away(cell, foot);
        let long = x.hypot(y);
        let lee = (x * LEE[0] + y * LEE[1]) / long.max(CELL);
        let at = middle(cell);
        let wide = WIDE * (0.7 + 0.25 * lee + 0.6 * noise(7411, at, 2));
        let part = (1. - long / wide).max(0.);
        let much = 0.45 + 0.3 * noise(7412, at, 1) + 0.25 * noise(7413, at, 4) + 0.15 * lee;
        let blown = 1. - (f32::from(under[cell]) / f32::from(UNDER)).powi(2);
        HIGH * much * part * part * holds(foot) * stays * blown
    };

    let mut out = Blanket::default();
    let heights: Vec<f32> = (0..SIDE * SIDE).map(high).collect();
    let mut known: Vec<Option<u32>> = vec![None; SIDE * SIDE];
    for y in 0..SIDE - 1 {
        for x in 0..SIDE - 1 {
            let corners = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(u, v)| (y + v) * SIDE + x + u);
            if corners.iter().all(|&c| heights[c] < DEEP)
                || corners.iter().any(|&c| ground[c].is_none())
            {
                continue;
            }
            let [a, b, c, d] = corners.map(|cell| {
                *known[cell].get_or_insert_with(|| {
                    let [x, y] = middle(cell);
                    let low = ground[cell].map_or(0., |g| g.0) - DEEP;
                    out.positions.extend([x, low, y]);
                    out.uv.extend([heights[cell] / THICK, 1.]);
                    out.normals.extend([0.; 3]);
                    (out.uv.len() / 2 - 1) as u32
                })
            });
            out.indices.extend([a, c, b, b, c, d]);
        }
    }
    out.round(THICK);
    out
}

#[cfg(test)]
mod tests {
    use super::super::blanket::Top;
    use super::*;

    const ROOM: PitRoomContext = PitRoomContext {
        seed: game_sim::mobpit::DEFAULT_SEED,
        x: 1,
        y: 2,
    };

    /// The sides of a box that stands on the ground, and its top.
    fn block(lo: [f32; 2], hi: [f32; 2], from: f32, to: f32) -> (Vec<[V3; 3]>, Vec<Top>) {
        let ring = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        let faces = (0..4).flat_map(|i| {
            let [a, b] = [ring[i], ring[(i + 1) % 4]];
            let [p, q] = [a, b].map(|v| [v[0], from, v[1]]);
            let [r, s] = [a, b].map(|v| [v[0], to, v[1]]);
            [[p, q, r], [q, r, s]]
        });
        let [a, b, c, d] = [ring[0], ring[1], ring[3], ring[2]].map(|v| [v[0], to, v[1]]);
        (faces.collect(), Top::of_side([a, b, c, d]).collect())
    }

    /// Where it lies and how high, for all that sticks out of level ground.
    fn heaps((faces, tops): (Vec<[V3; 3]>, Vec<Top>)) -> Vec<[f32; 3]> {
        let feet = feet(faces, |_, _| 0.);
        let bank = against(&feet, &Field::new(&tops), &ROOM, |_| Some((0., 1.)));
        let up = bank.normals.as_chunks::<3>().0;
        assert!(up.iter().all(|n| n[1] > 0.7));
        let points = bank.positions.as_chunks::<3>().0.iter();
        let points = points.zip(bank.uv.as_chunks::<2>().0);
        points
            .map(|(p, uv)| [p[0], p[1] + THICK * uv[0], p[2]])
            .filter(|p| p[1] > 1e-3)
            .collect()
    }

    fn highest(heaps: &[[f32; 3]], within: impl Fn(f32, f32) -> bool) -> f32 {
        let those = heaps.iter().filter(|p| within(p[0], p[2]));
        those.fold(0., |high, p| high.max(p[1]))
    }

    #[test]
    fn it_leans_on_a_wall_and_runs_out_before_it() {
        let heaps = heaps(block([-3., -0.2], [3., 0.2], -1., 2.));
        for side in [-1., 1.] {
            let from = |lo: f32, hi: f32| {
                highest(&heaps, |x, y| {
                    x.abs() < 2. && (lo..hi).contains(&(side * y))
                })
            };
            let (close, out) = (from(0.2, 0.45), from(0.7, 0.9));
            assert!(close > 0.08 && close < SHIN, "{close}");
            assert!(out < 0.6 * close, "{out} beside {close}");
        }
        assert_eq!(highest(&heaps, |_, y| y.abs() > 0.2 + 1.6 * WIDE), 0.);
    }

    #[test]
    fn a_thin_post_and_a_kerb_hold_little() {
        let post = heaps(block([0., 0.], [0.08, 0.08], -1., 2.));
        assert!(highest(&post, |_, _| true) < 0.12);
        assert!(heaps(block([-3., -0.2], [3., 0.2], -1., 0.3)).is_empty());
    }

    #[test]
    fn a_stem_stands_in_a_collar_of_it() {
        let feet: Vec<_> = of_stem([3., 4.], 0.3).collect();
        let bank = against(&feet, &Field::new(&[]), &ROOM, |_| Some((1., 1.)));
        let points = bank.positions.as_chunks::<3>().0;
        assert!(points.iter().all(|p| (p[0] - 3.).hypot(p[2] - 4.) < 2.));
        let lifts = bank.uv.as_chunks::<2>().0.iter().map(|uv| THICK * uv[0]);
        assert!(lifts.fold(0., f32::max) > 0.15);
        // None in water, and none where there is no ground.
        for ground in [Some((1., 0.)), None] {
            let bank = against(&feet, &Field::new(&[]), &ROOM, |_| ground);
            assert_eq!(bank, Blanket::default());
        }
    }

    #[test]
    fn it_comes_no_further_under_a_roof_than_it_is_blown() {
        let (faces, _) = block([-3., -0.2], [3., 0.2], -1., 3.);
        let (_, roof) = block([-4., -4.], [4., 0.2], 3., 3.2);
        let heaps = heaps((faces, roof));
        assert!(highest(&heaps, |x, y| x.abs() < 2. && y > 0.2) > 0.08);
        assert_eq!(highest(&heaps, |x, y| x.abs() < 2. && y < -0.2), 0.);
    }

    #[test]
    fn that_of_a_whole_room_is_light() {
        use game_sim::mobpit::{pit_room, terrain};
        let ground = terrain(&ROOM);
        let (mesh, _) = super::super::build_finished(&ROOM, &pit_room(&ROOM), &ground);
        let height = |x, y| ground.surface(x, y).map_or(0., |s| s.0);
        let feet = of_mesh(&mesh, height);
        let tops = super::super::blanket::of_mesh(&mesh, height);
        let field = Field::new(&tops);
        let bank = against(&feet, &field, &ROOM, |[x, y]| Some((height(x, y), 1.)));
        let count = bank.indices.len() / 3;
        assert!((500..20_000).contains(&count), "{count}");
        let mut all = Blanket::over(&field);
        let first = all.positions.len() / 3;
        all.append(bank.clone());
        assert_eq!(all.positions[3 * first..], bank.positions);
        let last = all.indices[all.indices.len() - bank.indices.len()..].iter();
        assert!(last
            .zip(&bank.indices)
            .all(|(&a, &b)| a == first as u32 + b));
    }
}
