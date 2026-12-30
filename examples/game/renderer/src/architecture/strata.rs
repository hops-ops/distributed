//! What the bare rock of a room is, and the columns that basalt stands in.
use super::*;
use game_sim::mobpit::upland::{column, Rock, Upland, COLUMNS};

/// The rock at a place. Level country shows what its stones are made of.
#[cfg(target_arch = "wasm32")]
pub fn rock(upland: &Upland, biome: u8, x: f32, y: f32) -> Rock {
    if !upland.level() {
        return upland.rock(x, y);
    }
    match biome {
        0 => Rock::Slate,
        1 => Rock::Sandstone,
        2 => Rock::Basalt,
        _ => Rock::Granite,
    }
}

/// The pair of numbers stone.wgsl tells a rock by.
#[cfg(target_arch = "wasm32")]
pub fn code(rock: Rock) -> [f32; 2] {
    match rock {
        Rock::Granite => [0., 0.],
        Rock::Sandstone => [1., 0.],
        Rock::Slate => [0., 1.],
        Rock::Basalt => [1., 1.],
    }
}

/// What a stone is of that water carried here: half of them came from other country.
#[cfg(target_arch = "wasm32")]
pub fn carried(local: Rock, roll: f32) -> Rock {
    use Rock::*;
    let kinds = [Granite, Sandstone, Slate, Basalt];
    *kinds.get((8. * roll) as usize).unwrap_or(&local)
}

/// How far to sink the ground so that it does not show between columns.
#[cfg(target_arch = "wasm32")]
pub fn sunk(upland: &Upland, x: f32, y: f32) -> f32 {
    if upland.level() || upland.rock(x, y) != Rock::Basalt {
        return 0.;
    }
    (1.5 * (upland.crag(x, y) - LOWEST)).clamp(0., 3.)
}

/// Bare rock lower than this has no column on it.
const LOWEST: f32 = 0.2;

/// One six-sided column on every piece of bare rock that the simulation has
/// levelled for it.
pub(super) fn columns(
    mesh: &mut Architecture,
    ctx: &PitRoomContext,
    upland: &Upland,
    color: [f32; 3],
) {
    if upland.level() {
        return;
    }
    let [wide, deep] = COLUMNS.map(|n| 2. * HALF / n as f32);
    let top = |[x, y]: [f32; 2]| {
        (upland.rock(x, y) == Rock::Basalt && upland.crag(x, y) > LOWEST).then(|| upland.at(x, y))
    };
    // Corners of the cell that lies nearest to a column, seen from above.
    let half = wide / 2.;
    let point = (half * half + deep * deep) / (2. * deep);
    let side = point - half * half / deep;
    let corners = [
        [half, -side],
        [half, side],
        [0., point],
        [-half, side],
        [-half, -side],
        [0., -point],
    ];
    let across = [
        [wide, 0.],
        [half, deep],
        [-half, deep],
        [-wide, 0.],
        [-half, -deep],
        [half, -deep],
    ];
    for j in 0..COLUMNS[1] {
        for i in 0..COLUMNS[0] {
            let [x, y] = column(
                (i as f32 + 0.5 * (j % 2) as f32) * wide - HALF,
                j as f32 * deep - HALF,
            );
            let Some(high) = top([x, y]) else {
                continue;
            };
            let around = across.map(|[dx, dy]| [x + dx, y + dy]);
            let foot = around.map(|at| top(at).unwrap_or_else(|| upland.at(at[0], at[1]) - 0.4));
            // Three columns share a corner, wherever they are counted from.
            let rim = corners.map(|[dx, dy]| {
                let (u, v) = (x + dx, y + dy);
                let id = |p: f32, room: i32| (p * 20.).round() as i32 + room * 800;
                let key = grid::mix(ctx.seed, 15613, id(u, ctx.x), id(v, ctx.y));
                let stray = |k| 0.26 * (grid::unit(grid::hash32(key ^ k)) - 0.5);
                [u + stray(1), v + stray(2)]
            });
            let toward = |[u, v]: [f32; 2], share: f32, h: f32| {
                [x + (u - x) * share, h, y + (v - y) * share]
            };
            let tint = tint(
                color,
                0.86 + 0.28 * grid::unit(grid::mix(ctx.seed, 15614, i, j)),
            );
            let cap = rim.map(|p| toward(p, 0.90, high));
            let mut lid = cap;
            lid.reverse();
            mesh.face_as(&lid, tint, Surface::Rock);
            for k in 0..6 {
                let next = (k + 1) % 6;
                let edge = |p, h| toward(p, 0.985, h);
                let brow = high - 0.07;
                let (a, b) = (rim[k], rim[next]);
                mesh.face_as(
                    &[cap[k], cap[next], edge(b, brow), edge(a, brow)],
                    tint,
                    Surface::Rock,
                );
                if foot[k] < brow {
                    let low = foot[k] - 0.15;
                    mesh.face_as(
                        &[edge(a, brow), edge(b, brow), edge(b, low), edge(a, low)],
                        tint,
                        Surface::Rock,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pass in basalt country, client/index.html.
    const ROOM: (i32, i32) = (-3, -13);

    #[test]
    fn columns_stand_on_the_rock_and_face_up() {
        let ctx = PitRoomContext {
            seed: game_sim::mobpit::DEFAULT_SEED,
            x: ROOM.0,
            y: ROOM.1,
        };
        let upland = upland(ctx.seed, ROOM);
        let mut mesh = Architecture::default();
        columns(&mut mesh, &ctx, &upland, [0.5; 3]);
        assert!((30_000..90_000).contains(&mesh.indices.len()));
        let points = mesh.positions.as_chunks::<3>().0;
        for face in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = face.map(|i| points[i as usize]);
            let up = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
            assert!(up > -1e-4, "{a:?} {b:?} {c:?}");
        }
        let tallest = points.iter().map(|p| p[1]).fold(0., f32::max);
        assert!(tallest > 30., "{tallest}");
    }
}
