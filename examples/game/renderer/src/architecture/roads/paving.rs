//! Hand-set paving within the surveyed road mask.
use super::*;

// Sink the bevel into the terrain. The only surface visible between stones
// is the original continuous ground, including along wet banks.
const FOOT: f32 = -0.010;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Finish {
    class: u8,
    inlay: bool,
}

impl Finish {
    fn at(tiles: &[u8], plaza: [f32; 2], tile: usize) -> Self {
        let class = tiles[tile];
        Self {
            class,
            inlay: class == 3 && (1.0..1.48).contains(&distance(tile_center(tile), plaza)),
        }
    }

    fn stone(self, palette: &Palette) -> Color {
        let stone = blend(palette.rock, palette.stone, 0.56);
        let value = stone[0] * 0.21 + stone[1] * 0.72 + stone[2] * 0.07;
        let mineral = blend(stone, [value; 3], 0.42);
        match self.class {
            // Setts of slate around the square.
            _ if self.inlay => blend(mineral, [0.17, 0.19, 0.21], 0.62),
            1 => blend(mineral, palette.rock, 0.21),
            4 => blend(mineral, [0.68, 0.58, 0.48], 0.28),
            _ => mineral,
        }
    }

    fn surface(self) -> Surface {
        if self.inlay {
            Surface::PavingInlay
        } else {
            Surface::Paving
        }
    }
}

fn at(ground: Bed, [x, z]: [f32; 2], relief: f32) -> Point {
    [x, ground(x, z) + relief, z]
}

fn grid_point(col: usize, row: usize) -> [f32; 2] {
    [col, row].map(|i| i as f32 * TILE - HALF)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Patch {
    col: usize,
    row: usize,
    cols: usize,
    rows: usize,
}

impl Patch {
    fn tiles(self) -> impl Iterator<Item = usize> {
        (self.row..self.row + self.rows)
            .flat_map(move |row| (self.col..self.col + self.cols).map(move |col| row * TILES + col))
    }

    fn bed_is_planar(self, ground: &RoomTerrain) -> bool {
        let sample = |dx, dz| {
            let [x, z] = grid_point(self.col + dx, self.row + dz);
            height(ground, x, z)
        };
        let a = sample(0, 0);
        let slope_x = sample(1, 0) - a;
        let slope_z = sample(0, 1) - a;
        let (mut low, mut high) = (0_f32, 0_f32);
        for z in 0..=self.rows {
            for x in 0..=self.cols {
                let residual = sample(x, z) - a - x as f32 * slope_x - z as f32 * slope_z;
                low = low.min(residual);
                high = high.max(residual);
            }
        }
        // The terrain and the stone are piecewise linear. If both depart
        // from this plane by at most this range, the crown clears the bed
        // even between their vertices.
        low > -0.070 && high < 0.070
    }
}

type Xz = [f32; 2];

/// How high the ground is under a stone.
type Bed<'a> = &'a dyn Fn(f32, f32) -> f32;

enum Support {
    Slab(Patch, Finish),
    Point(Xz),
}

/// A paving slab spans up to four tiles. Keep it as one object, with
/// both parts of a fractured top and all the bevels in the same run.
#[derive(Default)]
pub(crate) struct Footings {
    runs: Vec<(std::ops::Range<usize>, Support)>,
    removed: Vec<usize>,
    complete: Option<Vec<u32>>,
}

impl Footings {
    pub(crate) fn point(&mut self, indices: std::ops::Range<usize>, point: Xz) {
        self.runs.push((indices, Support::Point(point)));
    }

    /// Where the loose stones lie, and their indices.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn stones(&self) -> impl Iterator<Item = (std::ops::Range<usize>, Xz)> + '_ {
        self.runs.iter().filter_map(|(run, support)| match support {
            Support::Point(at) => Some((run.clone(), *at)),
            Support::Slab(..) => None,
        })
    }

    /// Fractured flags keep their original mineral or glaze. A stable seed
    /// per tile seats the same pieces after another cut or a late arrival.
    pub(crate) fn shards(
        &self,
        mesh: &mut Architecture,
        ground: &RoomTerrain,
        palette: &Palette,
        seed: u32,
    ) {
        for &i in &self.removed {
            let Support::Slab(patch, finish) = self.runs[i].1 else {
                continue;
            };
            for tile in patch.tiles() {
                let mut rng = Random::new(grid::hash32(seed ^ tile as u32));
                if rng.sample() > 0.58 {
                    continue;
                }
                let mut p = tile_center(tile).map(|v| v + rng.range(-0.11, 0.11));
                // A broken paver cannot stick to a mine wall. Slide to
                // the foot of the bank before fitting its plane.
                for _ in 0..3 {
                    let Some((_, [sx, sy])) = ground.surface(p[0], p[1]) else {
                        break;
                    };
                    let slope = sx.hypot(sy);
                    if slope <= 0.91 {
                        break;
                    }
                    p[0] -= 0.32 * sx / slope;
                    p[1] -= 0.32 * sy / slope;
                }
                let [x, y] = p;
                let Some((bed, [sx, sy])) = ground.surface(x, y) else {
                    continue;
                };
                if sx.hypot(sy) > 0.91 {
                    continue;
                }
                let r = rng.range(0.115, 0.24);
                let w = r * rng.range(0.42, 0.91);
                let (s, c) = rng.range(0., std::f32::consts::TAU).sin_cos();
                let rise = rng.range(0.046, 0.105);
                let tilt = rng.range(-0.21, 0.21);
                // A straight split, two weathered corners and a chipped tip.
                // Follow the triangle plane through the centre of the piece.
                let edges = [
                    [-0.98, -0.79],
                    [rng.range(-0.23, 0.81), -1.],
                    [1., rng.range(-0.22, 0.42)],
                    [rng.range(-0.14, 0.82), 1.],
                    [rng.range(-0.95, -0.49), 0.76],
                ];
                let ring = |scale: f32, offset: f32| {
                    edges.map(|[a, b]| {
                        let (u, v) = (scale * r * a, scale * w * b);
                        let (dx, dy) = (u * c - v * s, u * s + v * c);
                        [x + dx, bed + sx * dx + sy * dy + tilt * u + offset, y + dy]
                    })
                };
                let low = ring(0.91, -0.085);
                let rim = ring(1., rise - 0.021);
                let cap = ring(0.85, rise);
                let color = tint(finish.stone(palette), rng.range(0.86, 1.21));
                mesh.join_as(&low, &rim, tint(color, 0.59), Surface::Paving);
                mesh.join_as(&rim, &cap, tint(color, 1.27), Surface::Paving);
                mesh.top_as(&cap, color, finish.surface());
            }
        }
    }

    fn update(&mut self, cuts: &game_sim::mobpit::earth::Excavation) -> bool {
        let dug = |[x, y]: Xz| cuts.disturbed(x, y);
        let removed: Vec<_> = self
            .runs
            .iter()
            .enumerate()
            .filter_map(|(i, (_, support))| {
                let loose = match support {
                    Support::Slab(patch, _) => patch.tiles().map(tile_center).any(dug),
                    Support::Point(p) => dug(*p),
                };
                loose.then_some(i)
            })
            .collect();
        if removed == self.removed {
            return false;
        }
        self.removed = removed;
        true
    }

    /// Babylon already owns the original triangles. Send only the ranges
    /// to omit. An empty list restores the intact batch after a reset.
    pub(crate) fn lost_ranges(
        &mut self,
        cuts: &game_sim::mobpit::earth::Excavation,
    ) -> Option<Vec<u32>> {
        self.update(cuts).then(|| {
            self.removed
                .iter()
                .flat_map(|&i| {
                    let range = &self.runs[i].0;
                    [range.start as u32, range.end as u32]
                })
                .collect()
        })
    }

    /// Original indices are retained only for a damaged batch. A reset
    /// or a replacement snapshot restores the exact original joints.
    pub(crate) fn recut(
        &mut self,
        indices: &[u32],
        cuts: &game_sim::mobpit::earth::Excavation,
    ) -> Option<Vec<u32>> {
        if !self.update(cuts) {
            return None;
        }
        if self.removed.is_empty() {
            return self.complete.take();
        }
        let all = self.complete.get_or_insert_with(|| indices.to_vec());
        let mut next = Vec::with_capacity(all.len());
        let mut start = 0;
        for &i in &self.removed {
            let range = &self.runs[i].0;
            next.extend_from_slice(&all[start..range.start]);
            start = range.end;
        }
        next.extend_from_slice(&all[start..]);
        Some(next)
    }
}

#[derive(Default)]
pub(crate) struct Dressing {
    caps: Vec<(std::ops::Range<usize>, f32)>,
    /// How high each of their vertices is over the ground.
    rises: Vec<f32>,
    pub(crate) footings: Footings,
}

impl Dressing {
    /// Reserve UV2.x for exposure to the joint. Each top fan interpolates
    /// out to its own irregular perimeter. UV2.y is a whole number for each
    /// stone plus 0.1 plus the height over the ground in eighths of a metre.
    pub(crate) fn project(self, uv: &mut [f32]) -> Footings {
        let uv = uv.as_chunks_mut::<2>().0;
        let mut rises = self.rises.into_iter();
        for (range, salt) in self.caps {
            let first = range.start;
            for (uv, rise) in uv[range].iter_mut().zip(&mut rises) {
                *uv = [1., salt + (0.1 + 8. * rise).clamp(0.02, 0.98)];
            }
            uv[first][0] = 0.;
        }
        self.footings
    }
}

#[derive(Clone, Copy)]
struct Site {
    key: u32,
    point: Xz,
    patch: Patch,
    finish: Finish,
    folded: bool,
}

fn diff(a: Xz, b: Xz) -> Xz {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: Xz, b: Xz) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn along(a: Xz, b: Xz, t: f32) -> Xz {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}

#[derive(Default)]
pub(in crate::architecture) struct Outline {
    pub ring: Vec<Xz>,
    scratch: Vec<Xz>,
}

impl Outline {
    /// Retain points on the inward side of a line. Work in local metres
    /// relative to the site, even in rooms with negative coordinates.
    pub fn clip(&mut self, normal: Xz, offset: f32) {
        let Some(&mut_a) = self.ring.last() else {
            return;
        };
        let mut a = mut_a;
        let mut u = dot(a, normal) - offset;
        if u <= 0. && self.ring.iter().all(|&b| dot(b, normal) <= offset) {
            return;
        }
        self.scratch.clear();
        for &b in &self.ring {
            let v = dot(b, normal) - offset;
            if (u < 0. && v > 0.) || (v < 0. && u > 0.) {
                self.scratch.push(along(a, b, u / (u - v)));
            }
            if v <= 0. {
                self.scratch.push(b);
            }
            a = b;
            u = v;
        }
        std::mem::swap(&mut self.ring, &mut self.scratch);
    }

    pub fn compact(&mut self) {
        // A chord always remains within the convex cell. Remove near-zero
        // slivers produced by the intersection of nearly coincident planes.
        self.scratch.clear();
        for &p in &self.ring {
            if self.scratch.last().is_none_or(|&q| distance(p, q) > 0.025) {
                self.scratch.push(p);
            }
        }
        if self.scratch.len() > 3
            && distance(self.scratch[0], *self.scratch.last().unwrap()) < 0.025
        {
            self.scratch.pop();
        }
        std::mem::swap(&mut self.ring, &mut self.scratch);
        // Remove a corner only when replacing it with a chord moves the
        // outline less than the width of a weathered edge. Convexity keeps
        // the new segment entirely within the reserved stone.
        for i in (0..self.ring.len()).rev() {
            let n = self.ring.len();
            if n <= 4 {
                break;
            }
            let a = self.ring[(i + n - 1) % n];
            let b = self.ring[i];
            let c = self.ring[(i + 1) % n];
            let [x, z] = diff(b, a);
            let [u, v] = diff(c, a);
            if (x * v - z * u).abs() < 0.013 * distance(a, c) {
                self.ring.remove(i);
            }
        }
    }

    fn fit(&mut self, site: Site, sites: &[Site], owner: &[usize], ground: &RoomTerrain) {
        let point = site.point;
        let patch = site.patch;
        let extent = if site.folded { TILE / 2. } else { 0.94 };
        self.ring.clear();
        self.ring.extend([
            [-extent, -extent],
            [extent, -extent],
            [extent, extent],
            [-extent, extent],
        ]);
        if site.folded {
            // Keep the stone inside its cell and cut across one corner,
            // even where the terrain prevents joining another tile.
            let signs = [1, 2].map(|bit| if site.key & bit == 0 { -1. } else { 1. });
            let cut = grid::unit(grid::hash32(site.key ^ 0x21bf_dd13));
            self.clip(signs, 0.300 + 0.105 * cut);
            return;
        }
        // The survey defines where roads are allowed. It does not define
        // where the joints go. Cut the bisectors to the neighbouring seeds.
        let lo = |n: usize| n.saturating_sub(4);
        let hi = |n: usize| (n + 5).min(TILES);
        let home = patch.col + patch.row * TILES;
        for z in lo(patch.row)..hi(patch.row) {
            for x in lo(patch.col)..hi(patch.col) {
                let i = owner[z * TILES + x];
                if i == usize::MAX || i == owner[home] {
                    continue;
                }
                let other = sites[i];
                if other.finish.inlay != site.finish.inlay || other.folded {
                    continue;
                }
                let d = diff(other.point, point);
                self.clip(d, dot(d, d) * 0.5);
            }
        }
        // Trim the polygon to its local survey. A supporting line at the
        // closest point of each forbidden square also protects concave turns.
        let mut min = [0.; 2];
        let mut max = [0.; 2];
        for &v in &self.ring {
            for k in 0..2 {
                min[k] = f32::min(min[k], v[k]);
                max[k] = f32::max(max[k], v[k]);
            }
        }
        let tile = |x: f32| ((x + HALF) / TILE).floor() as i32;
        let a = grid_point(patch.col, patch.row);
        let base = height(ground, a[0], a[1]);
        let sx = (height(ground, a[0] + TILE, a[1]) - base) / TILE;
        let sz = (height(ground, a[0], a[1] + TILE) - base) / TILE;
        for z in tile(point[1] + min[1])..=tile(point[1] + max[1]) {
            for x in tile(point[0] + min[0])..=tile(point[0] + max[0]) {
                let start = [x, z].map(|n| n as f32 * TILE - HALF);
                if [x, z].iter().all(|n| (0..TILES as i32).contains(n)) {
                    let i = owner[z as usize * TILES + x as usize];
                    if i == owner[home] {
                        continue;
                    }
                    if i != usize::MAX
                        && !sites[i].folded
                        && sites[i].finish.inlay == site.finish.inlay
                    {
                        let agrees = [[0., 0.], [0., TILE], [TILE, 0.], [TILE, TILE]]
                            .into_iter()
                            .all(|[u, v]| {
                                let [x, z] = [start[0] + u, start[1] + v];
                                (height(ground, x, z) - base - (x - a[0]) * sx - (z - a[1]) * sz)
                                    .abs()
                                    < 0.110
                            });
                        if agrees {
                            continue;
                        }
                    }
                }
                let nearest = std::array::from_fn(|k| point[k].clamp(start[k], start[k] + TILE));
                let d = diff(nearest, point);
                self.clip(d, dot(d, d));
            }
        }
        self.compact();
    }
}

pub(crate) fn emit(
    road: &RoadNetwork,
    mesh: &mut Architecture,
    ground: &RoomTerrain,
    palette: &Palette,
    seed: u32,
) -> Dressing {
    emit_tiles(road.tiles(), road.plaza(), mesh, ground, palette, seed)
}

pub(super) fn emit_tiles(
    tiles: &[u8],
    plaza: [f32; 2],
    mesh: &mut Architecture,
    ground: &RoomTerrain,
    palette: &Palette,
    seed: u32,
) -> Dressing {
    let mut sites = Vec::new();
    let mut owner = vec![usize::MAX; tiles.len()];
    let mut dressing = Dressing::default();
    let mut claimed = vec![false; tiles.len()];
    for tile in 0..tiles.len() {
        let finish = Finish::at(tiles, plaza, tile);
        if finish.class == 0 || claimed[tile] {
            continue;
        }
        let key = grid::hash32(seed ^ (tile as u32).wrapping_mul(0x9e37_79b9));
        let mut rng = Random::new(key);
        let single = Patch {
            col: tile % TILES,
            row: tile / TILES,
            cols: 1,
            rows: 1,
        };
        let mut patch = single;
        let along_x = rng.range(0., 1.) < 0.52;
        let prefer_slab = rng.sample() < 0.83;
        let crossed = if along_x {
            [[2, 1], [1, 2]]
        } else {
            [[1, 2], [2, 1]]
        };
        if !finish.inlay && rng.range(0., 1.) < 0.93 {
            // A sheltered stretch can take a broad stone. Narrow and sloping
            // runs fit smaller pieces. Never extend past this room's mask.
            let broad = prefer_slab.then_some([2, 2]);
            for [cols, rows] in broad.into_iter().chain(crossed) {
                let candidate = Patch {
                    cols,
                    rows,
                    ..single
                };
                if candidate.row + rows <= TILES
                    && candidate.col + cols <= TILES
                    && candidate
                        .tiles()
                        .all(|i| !claimed[i] && tiles[i] != 0 && !Finish::at(tiles, plaza, i).inlay)
                    && candidate.bed_is_planar(ground)
                {
                    patch = candidate;
                    break;
                }
            }
        }
        for i in patch.tiles() {
            claimed[i] = true;
            owner[i] = sites.len();
        }

        let lo = grid_point(patch.col, patch.row);
        let sample = |x: f32, z: f32| height(ground, lo[0] + x, lo[1] + z);
        let fold = sample(0., 0.) + sample(TILE, TILE) - sample(TILE, 0.) - sample(0., TILE);
        let folded = patch.cols == 1 && patch.rows == 1 && fold.abs() > 0.070;
        let jitter = if folded { 0. } else { 0.39 };
        let point = std::array::from_fn(|i| {
            let n = if i == 0 { patch.cols } else { patch.rows };
            lo[i] + TILE * (n as f32 * 0.5 + rng.range(-jitter, jitter))
        });
        sites.push(Site {
            key,
            point,
            patch,
            finish,
            folded,
        });
    }
    let mut shape = Outline::default();
    let mut half = Outline::default();
    let bed = |x: f32, z: f32| height(ground, x, z);
    for &site in &sites {
        let first = mesh.indices.len();
        let mut rng = Random::new(site.key ^ 0x2bb5_f00d);
        shape.fit(site, &sites, &owner, ground);
        if !site.folded && !site.finish.inlay && shape.ring.len() >= 5 && rng.sample() < 0.065 {
            // Occasionally a slab has fractured all the way through. Keep
            // both halves fitted to the same joint with different patina.
            let (x, z) = rng.range(0., std::f32::consts::TAU).sin_cos();
            let axis = [x, z];
            let margin = shape
                .ring
                .iter()
                .map(|&p| dot(p, axis))
                .fold((0_f32, 0_f32), |(a, b), t| (t.min(a), t.max(b)));
            if margin.0 < -0.165 && margin.1 > 0.165 {
                half.ring.clone_from(&shape.ring);
                shape.clip(axis, 0.);
                half.clip([-x, -z], 0.);
                half.compact();
                shape.compact();
                emit_stone(
                    mesh,
                    &bed,
                    site,
                    &half.ring,
                    palette,
                    &mut rng,
                    &mut dressing,
                );
            }
        }
        emit_stone(
            mesh,
            &bed,
            site,
            &shape.ring,
            palette,
            &mut rng,
            &mut dressing,
        );
        dressing.footings.runs.push((
            first..mesh.indices.len(),
            Support::Slab(site.patch, site.finish),
        ));
    }
    dressing
}

/// The same stones between two corners of a slope that something else holds up.
pub(in crate::architecture) fn flags(
    mesh: &mut Architecture,
    [lo, hi]: [Xz; 2],
    slope: Bed,
    palette: &Palette,
    seed: u32,
    dressing: &mut Dressing,
) {
    const PITCH: f32 = 0.74;
    let count = [0, 1].map(|k| ((hi[k] - lo[k]) / PITCH).round().max(1.) as usize);
    let size = |k: usize| (hi[k] - lo[k]) / count[k] as f32;
    let mut rng = Random::new(seed);
    let points: Vec<Xz> = (0..count[0] * count[1])
        .map(|i| {
            let cell = [i % count[0], i / count[0]];
            std::array::from_fn(|k| {
                lo[k] + size(k) * (cell[k] as f32 + 0.5 + rng.range(-0.36, 0.36))
            })
        })
        .collect();
    for (i, &point) in points.iter().enumerate() {
        let [a, b] = [diff(lo, point), diff(hi, point)];
        let mut shape = Outline::default();
        shape.ring.extend([a, [b[0], a[1]], b, [a[0], b[1]]]);
        for &other in points.iter().filter(|&&p| p != point) {
            let d = diff(other, point);
            shape.clip(d, dot(d, d) * 0.5);
        }
        shape.compact();
        let site = Site {
            key: grid::hash32(seed ^ i as u32),
            point,
            patch: Patch {
                col: 0,
                row: 0,
                cols: 1,
                rows: 1,
            },
            finish: Finish {
                class: 2,
                inlay: false,
            },
            folded: false,
        };
        let rng = &mut Random::new(site.key);
        emit_stone(mesh, slope, site, &shape.ring, palette, rng, dressing);
    }
}

type Rim = (Point, Point, Color);

/// The bed is piecewise planar. The largest gap under a straight edge is
/// at an intersection with a terrain grid line or the cell's diagonal.
/// Insert a shared bend in the bevel and the crown only where needed.
fn seat_edge(ground: Bed, a: Rim, b: Rim, depth: u8, out: &mut Vec<Rim>) {
    let [x, h, z] = a.0;
    let [u, k, v] = b.0;
    let mut worst = 0.009;
    let mut split = None;
    if depth < 5 && (u - x).abs().max((v - z).abs()) > 0.04 {
        for (lo, hi) in [(x, u), (z, v), (x - z, u - v)] {
            let mut seam = (lo.min(hi) / TILE).floor() * TILE + TILE;
            while seam < lo.max(hi) {
                let t = (seam - lo) / (hi - lo);
                seam += TILE;
                if !(0.027..0.973).contains(&t) {
                    continue;
                }
                let [p, q] = along([x, z], [u, v], t);
                let f = at(ground, [p, q], FOOT);
                let offset = f[1] - (h + (k - h) * t);
                let sag = if offset > 0. { offset * 0.56 } else { -offset };
                if sag > worst {
                    worst = sag;
                    split = Some((t, f));
                }
            }
        }
    }
    if let Some((t, f)) = split {
        let p = along([a.1[0], a.1[2]], [b.1[0], b.1[2]], t);
        let rise = |p: Rim| p.1[1] - ground(p.1[0], p.1[2]);
        let bend = (
            f,
            at(ground, p, rise(a) * (1. - t) + rise(b) * t),
            blend(a.2, b.2, t),
        );
        seat_edge(ground, a, bend, depth + 1, out);
        seat_edge(ground, bend, b, depth + 1, out);
    } else {
        out.push(a);
    }
}

fn emit_stone(
    mesh: &mut Architecture,
    ground: Bed,
    site: Site,
    shape: &[Xz],
    palette: &Palette,
    rng: &mut Random,
    dressing: &mut Dressing,
) {
    if shape.len() < 3 {
        return;
    }
    let center = if site.folded {
        [0., 0.]
    } else {
        std::array::from_fn(|axis| shape.iter().map(|p| p[axis]).sum::<f32>() / shape.len() as f32)
    };
    let place = |p: Xz, t: f32, y: f32| {
        let v = along(center, p, t);
        at(ground, [v[0] + site.point[0], v[1] + site.point[1]], y)
    };
    let mut edge = Vec::with_capacity(shape.len() * 2 + 4);
    let mut longest = 0;
    let mut span = 0.;
    for (i, &v) in shape.iter().enumerate() {
        let d = distance(v, shape[(i + 1) % shape.len()]) * rng.range(0.77, 1.19);
        if d > span {
            longest = i;
            span = d;
        }
    }
    let glazed = site.finish.inlay;
    let wear = rng.range(0.45, 1.16);
    let breakage = !site.folded && !glazed && span > 0.42 && rng.sample() < 0.66;
    for i in 0..shape.len() {
        let p = shape[i];
        let q = shape[(i + 1) % shape.len()];
        let prev = shape[(i + shape.len() - 1) % shape.len()];
        let l = distance(p, q);
        let back = distance(p, prev);
        if (site.folded && i == longest
            || rng.sample() < 0.110
            || (i == longest && rng.sample() < 0.09))
            && l.min(back) > 0.115
        {
            // A worn arris. Unequal bites break the two adjoining courses.
            let d = wear * rng.range(0.029, 0.110) * if glazed { 0.4 } else { 1. };
            edge.push((
                along(p, prev, (d * rng.range(0.55, 1.3) / back).min(0.35)),
                rng.range(0.0, 0.28),
            ));
            edge.push((along(p, q, (d / l).min(0.29)), rng.range(0.0, 0.33)));
        } else {
            edge.push((p, 0.));
        }
        if i == longest && breakage {
            // The missing flake is concave. Retract each inserted point
            // along its ray to keep the fan star-shaped, including the foot.
            let t = rng.range(0.39, 0.61);
            let seam = along(p, q, t);
            let bite = (rng.range(0.033, 0.085) / distance(seam, center)).min(0.35);
            edge.push((along(seam, center, bite), bite * 1.6));
        }
    }
    // On single folded cells, split the fan on the same diagonal as the bed.
    if site.folded {
        let edges = std::mem::take(&mut edge);
        for (i, &(a, d)) in edges.iter().enumerate() {
            let (b, h) = edges[(i + 1) % edges.len()];
            edge.push((a, d));
            let u = a[0] - a[1];
            let v = b[0] - b[1];
            if u * v < -1e-7 {
                let t = u / (u - v);
                let k = a[0] + (b[0] - a[0]) * t;
                edge.push(([k, k], d + (h - d) * t));
            }
        }
    }
    let [r, g, b] = site.finish.stone(palette);
    // A path is laid from one quarry.
    let tint_shift = rng.range(-0.025, 0.04);
    let color = tint(
        [r * (1. + tint_shift), g, b * (1. - tint_shift)],
        rng.range(0.83, 1.15),
    );
    let base = if glazed {
        0.054
    } else {
        rng.range(0.033, 0.049)
    };
    let tilt = [rng.range(-0.018, 0.018), rng.range(-0.019, 0.019)];
    let cut = rng.range(0.005, 0.013);
    let relief = base + rng.range(-0.001, 0.011);
    let surface = site.finish.surface();
    let n = edge.len();
    let start = mesh.materials.len();
    let mut vertex = |p: Point, c: Color| {
        mesh.positions.extend(p);
        mesh.colors.extend(c);
        mesh.materials.push(surface);
    };
    vertex(place(center, 0., relief), tint(color, 1.04));
    let mut ends = Vec::with_capacity(n);
    for (p, damage) in edge {
        let len = distance(p, center).max(0.006);
        let y = (base + dot(diff(p, center), tilt) - damage * 0.020 + rng.range(-0.005, 0.004))
            .clamp(0.024, 0.069);
        let over = cut * rng.range(0.19, 0.77);
        let inward = over + rng.range(0.005, 0.016) + damage * 0.027;
        let a = place(p, 1. - (over / len).min(0.11), FOOT);
        let b = place(p, 1. - (inward / len).min(0.32), y);
        let c = tint(color, rng.range(0.84, 1.02) * (1. - damage * 0.25));
        ends.push((a, b, c));
    }
    let mut rim = Vec::with_capacity(n);
    for i in 0..n {
        seat_edge(ground, ends[i], ends[(i + 1) % n], 0, &mut rim);
    }
    for &(_, b, c) in &rim {
        vertex(b, c);
    }
    let n = rim.len();
    let apex = start as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.indices
            .extend([apex, apex + 1 + j as u32, apex + 1 + i as u32]);
        let (a, b, u) = rim[i];
        let (d, c, v) = rim[j];
        let first = mesh.colors.len();
        mesh.face_as(&[a, b, c, d], u, surface);
        let pigments = [
            tint(color, 0.52),
            tint(u, 0.93),
            tint(v, 0.93),
            tint(color, 0.52),
        ];
        mesh.colors[first..first + 12].copy_from_slice(pigments.as_flattened());
    }
    dressing.rises.extend(
        mesh.positions.as_chunks::<3>().0[start..]
            .iter()
            .map(|&[x, y, z]| y - ground(x, z)),
    );
    dressing
        .caps
        .push((start..mesh.materials.len(), (64. * rng.sample()).floor()));
}
