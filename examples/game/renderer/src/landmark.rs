//! Buildings as they are seen from afar. Each is one shape, for how high it reaches above every
//! place, and five pictures of it: from above, and from its four sides.
use distributed_game_world::{
    architecture::{Color, Point},
    masonry::{Building, Frame, House, Material, Plan, Seat, BURNING, CLAD, COAT, COATED, FIRED},
};
use game_sim::grid;

pub(crate) const KINDS: [Building; Building::ALL.len()] = Building::ALL;
/// From above, from the front, and on around it.
const VIEWS: usize = 5;
/// Pixels along a picture.
const SIDE: usize = 256;
pub(crate) const SHEET: [usize; 2] = [VIEWS * SIDE, KINDS.len() * SIDE];
/// Of the places whose height is known this many are in a row, less one.
const CELLS: usize = 128;

/// The shape of a building around the middle of its lot, with the grass at 0.
#[derive(Default)]
pub(crate) struct Shape {
    pub positions: Vec<f32>,
    pub indices: Vec<u32>,
    /// Its pictures reach so far from the middle, and so high (m).
    pub reach: f32,
    pub tall: f32,
}

/// Pictures of all of them, a row for each. A pixel is what a building has there: the square
/// roots of its colour, and 1 for glass, 0 where one sees through it, or else a half. What
/// each house paints in its own colour is [`BOARDS`] there, [`DOORS`] or has what those have.
pub(crate) struct Album {
    pub pixels: Vec<u8>,
    pub shapes: Vec<Shape>,
    sitter: Option<Sitter>,
}

impl Default for Album {
    fn default() -> Self {
        Self {
            pixels: vec![0; 4 * SHEET[0] * SHEET[1]],
            shapes: Vec::new(),
            sitter: None,
        }
    }
}

/// Eight paints of houses, as in render/ruin/lumber.wgsl.
const COATS: [Color; 8] = [
    [0.64, 0.56, 0.40],
    [0.62, 0.43, 0.15],
    [0.30, 0.355, 0.245],
    [0.125, 0.185, 0.245],
    [0.42, 0.42, 0.405],
    [0.06, 0.063, 0.068],
    [0.045, 0.10, 0.062],
    [0.23, 0.04, 0.03],
];

/// Five paints of bricks with the mortar around them, as in render/ruin/brick.wgsl.
const FACTORY: [Color; 5] = [
    [0.215, 0.122, 0.083],
    [0.305, 0.14, 0.10],
    [0.155, 0.136, 0.126],
    [0.46, 0.37, 0.26],
    [0.615, 0.60, 0.56],
];

/// What the boards of a house have for a colour and besides it.
const BOARDS: (Color, f32) = ([0.5; 3], 0.375);
/// Its doors and shutters. Nothing else is as blue.
pub(crate) const DOORS: Color = [0., 0., 1.];

/// How the boards and the shingles of a house differ from those in the pictures, the colour
/// of its doors, and how bricks differ from boards. Those reach so high (m), or cover the
/// front if that is below 0.
pub(crate) fn tints(house: &House) -> [[f32; 4]; 4] {
    let [boards, doors] = [house.siding, house.accent].map(|paint| look(Material::Pine, paint));
    let [shingles, plain] = [house.roof, 0].map(|paint| look(Material::Shingle, paint));
    let bricks = look(Material::Brick, house.bricks.unwrap_or(FIRED));
    let by = |[r, g, b]: Color, [x, y, z]: Color, more: f32| [r / x, g / y, b / z, more];
    [
        by(boards, BOARDS.0, 1.),
        by(shingles, plain, 1.),
        by(doors, [1.; 3], 1.),
        by(bricks, BOARDS.0, house.bricked()),
    ]
}

/// What the shaders in render/ruin make of a material, on average.
pub(crate) fn look(material: Material, paint: u8) -> Color {
    use Material::*;
    match (material, paint) {
        (Sandstone, paint) if paint & 8 != 0 => [0.58, 0.47, 0.35],
        (Sandstone, _) => [0.49, 0.39, 0.30],
        (Granite, _) => [0.33, 0.31, 0.28],
        (Limestone, _) => [0.48, 0.455, 0.39],
        (Marble, _) => [0.61, 0.52, 0.43],
        (Plasterboard, 2) => [0.375, 0.44, 0.325],
        (Plasterboard, 5) => [0.77, 0.68, 0.50],
        (Plasterboard, 6) => [0.50, 0.555, 0.575],
        (Plasterboard, 7) => [0.56, 0.405, 0.31],
        (Plasterboard, 8) => [0.52, 0.52, 0.50],
        (Plasterboard, _) => [0.68, 0.64, 0.57],
        (Brick, 8) => [0.39, 0.23, 0.16],
        (Brick, FIRED..) => FACTORY[usize::from(paint / FIRED - 1).min(4)],
        (Brick, _) => [0.30, 0.205, 0.16],
        (Concrete | Reinforced, _) => [0.48, 0.47, 0.44],
        (Pine, 1) => [0.70, 0.69, 0.65],
        (Pine, 2) => [0.30, 0.08, 0.05],
        (Pine, 3) => [0.08, 0.13, 0.17],
        (Pine, BURNING) => [0.07, 0.065, 0.06],
        (Pine, CLAD..) if paint < COAT + 8 => COATS[usize::from(paint % 8)],
        (Pine | Oak, _) => [0.29, 0.25, 0.20],
        (Glass, _) => [0.05, 0.065, 0.07],
        (Slate, _) => [0.125, 0.135, 0.145],
        (Tile, _) => [0.36, 0.20, 0.13],
        (Shingle, 1) => [0.089, 0.086, 0.083],
        (Shingle, 2) => [0.192, 0.089, 0.053],
        (Shingle, _) => [0.148, 0.12, 0.092],
        (Iron, _) => [0.10, 0.09, 0.08],
        (Steel, _) => [0.45, 0.44, 0.40],
        (Tin, paint) if COATED.contains(&paint) => [0.66, 0.655, 0.63],
        (Leaf, _) => [0.10, 0.16, 0.05],
        _ => [0.40, 0.34, 0.27],
    }
}

/// Rain runs down old walls in streaks, and leaves soot on them, most of all high up.
fn soot([x, y, up]: Point, tall: f32) -> f32 {
    let noise = |x: f32, y: f32| {
        let cell = (x / 32.).floor();
        grid::noise(7, 0x5007, (cell as i32, 0), (x - 32. * cell, y), 1)
    };
    let along = x + 0.8 * y;
    let much = 0.55 * noise(0.45 * along, 0.22 * up)
        + 0.45 * noise(2.3 * along, 0.5 * up)
        + 0.25 * up / tall;
    ((much - 0.54) / 0.32).clamp(0., 1.)
}

/// The nearest thing at each pixel of a picture.
#[derive(Clone, Copy)]
struct Spot {
    near: f32,
    color: Color,
    /// What a pixel has besides its colour.
    what: f32,
}

const NOTHING: Spot = Spot {
    near: f32::MIN,
    color: [0.; 3],
    what: 0.5,
};

/// Each voxel at the outside of a stone, as points that lie no farther apart than `apart` (m).
fn points(seat: &Seat, on: &Frame, apart: f32, mut put: impl FnMut(Point)) {
    let parts = seat.cell().map(|v| (v / apart).ceil().max(1.) as usize);
    for i in seat.cells.iter() {
        let voxel = seat.voxel(i);
        if (0..3).all(|k| voxel[k] > 0 && voxel[k] + 1 < seat.grid[k]) {
            continue;
        }
        for part in 0..parts.iter().product() {
            let part = [
                part % parts[0],
                part / parts[0] % parts[1],
                part / (parts[0] * parts[1]),
            ];
            put(on.place(seat.point(std::array::from_fn(|k| {
                f32::from(voxel[k]) + (part[k] as f32 + 0.5) / parts[k] as f32
            }))));
        }
    }
}

/// One that is being painted.
struct Sitter {
    what: Building,
    plan: Plan,
    /// How many of its stones are in the pictures, and how many of those are finished.
    done: usize,
    finished: usize,
    reach: f32,
    tall: f32,
    views: Vec<Spot>,
}

impl Sitter {
    fn new(what: Building) -> Self {
        let size = what.size();
        let corner = [-0.5 * size[0], -0.5 * size[1], -what.depth()];
        let plan = what.plan(0x5ee, Frame::level(corner));
        let (mut wide, mut tall) = (0_f32, 0_f32);
        for [low, high] in plan.seats.iter().map(|seat| plan.box_of(seat)) {
            tall = tall.max(high[2]);
            if high[2] > 0. {
                let ends = [low[0], low[1], high[0], high[1]];
                wide = ends.iter().fold(wide, |wide, v| wide.max(v.abs()));
            }
        }
        Self {
            // The outermost cells stay empty, so that its walls close.
            reach: wide * CELLS as f32 / (CELLS - 2) as f32,
            tall,
            what,
            plan,
            done: 0,
            finished: 0,
            views: vec![NOTHING; VIEWS * SIDE * SIDE],
        }
    }

    /// Put some more stones into the pictures. Says whether there were any.
    fn paint(&mut self) -> bool {
        use Material::*;
        const PACE: usize = 30_000;
        let (reach, tall) = (self.reach, self.tall);
        let across = |v: f32| (0.5 + 0.5 * v / reach) * SIDE as f32;
        let apart = 1.9 * reach / SIDE as f32;
        // A pixel is as high as the building is for its size, so a point may cover a few.
        let half = 0.5 * apart / tall * SIDE as f32;
        let mut count = 0;
        while let Some(seat) = self.plan.seats.get(self.done).filter(|_| count < PACE) {
            let (color, what) = match (seat.material, self.what) {
                (Pine, Building::House(house)) if seat.paint == house.siding => BOARDS,
                (Pine, Building::House(house)) if seat.paint == house.accent => (DOORS, 0.5),
                (Glass, _) => (look(Glass, seat.paint), 1.),
                (material, _) => (look(material, seat.paint), 0.5),
            };
            // From above it is the shingles that have a colour of their own.
            let above = match (seat.material, self.what) {
                (Shingle, Building::House(_)) => BOARDS.1,
                _ => what,
            };
            let tone = 0.80 + 0.40 * grid::unit(grid::hash32(self.done as u32));
            let color = color.map(|v| v * tone);
            let old = matches!(
                seat.material,
                Sandstone | Granite | Limestone | Marble | Brick
            );
            let on = &self.plan.frames[usize::from(seat.frame)];
            points(seat, on, apart, |[x, y, up]| {
                count += 1;
                if up < 0. {
                    return;
                }
                let dirt = if old { soot([x, y, up], tall) } else { 0. };
                let soot = [0.42, 0.49, 0.54].map(|v| 1. - v * dirt);
                let color = std::array::from_fn(|k| color[k] * soot[k]);
                let mut put = |view: usize, u: f32, [low, high]: [f32; 2], near: f32| {
                    let what = if view == 0 { above } else { what };
                    let [u, low, high] = [u, low, high].map(|v| (v.max(0.) as usize).min(SIDE - 1));
                    for v in low..=high {
                        let spot = &mut self.views[u + SIDE * (v + SIDE * view)];
                        if near > spot.near {
                            *spot = Spot { near, color, what };
                        }
                    }
                };
                let [u, v] = [x, y].map(across);
                put(0, u, [v; 2], up);
                let rows = [-half, half].map(|by| up / tall * SIDE as f32 + by);
                for (view, u, near) in [(1, u, -y), (2, v, x), (3, u, y), (4, v, -x)] {
                    put(view, u, rows, near);
                }
            });
            self.done += 1;
        }
        count > 0
    }

    fn shape(&self) -> Shape {
        const WIDE: usize = SIDE / CELLS;
        let cells: Vec<_> = (0..CELLS * CELLS)
            .map(|cell| {
                let [x, y] = [cell % CELLS, cell / CELLS].map(|v| WIDE * v);
                (0..WIDE * WIDE)
                    .map(|i| self.views[x + i % WIDE + SIDE * (y + i / WIDE)].near)
                    .fold(0., f32::max)
            })
            .collect();
        let mut shape = cut(&cells, 0.02 * self.tall + 0.05);
        for p in shape.positions.as_chunks_mut::<3>().0 {
            for k in [0, 2] {
                p[k] = (2. * p[k] / CELLS as f32 - 1.) * self.reach;
            }
        }
        (shape.reach, shape.tall) = (self.reach, self.tall);
        shape
    }
}

impl Album {
    /// Paint a little more of them, which takes a few milliseconds. Says whether there was more.
    pub fn paint(&mut self) -> bool {
        let begun = self
            .sitter
            .as_ref()
            .is_some_and(|sitter| sitter.finished > 0);
        let row = self.shapes.len() - usize::from(begun);
        let Some(&what) = KINDS.get(row) else {
            return false;
        };
        let sitter = self.sitter.get_or_insert_with(|| Sitter::new(what));
        if sitter.paint() {
            return true;
        }
        // One of the pictures at a time.
        let view = sitter.finished;
        sitter.finished += 1;
        if view == 0 {
            self.shapes.push(sitter.shape());
        }
        if let Some(spots) = sitter.views.chunks_mut(SIDE * SIDE).nth(view) {
            let open = match view {
                0 => vec![false; spots.len()],
                _ => open(spots),
            };
            shade(spots, 2. * sitter.reach / SIDE as f32);
            spread(spots);
            for (i, (spot, open)) in spots.iter().zip(open).enumerate() {
                let to = 4 * (view * SIDE + i % SIDE + SHEET[0] * (row * SIDE + i / SIDE));
                let [r, g, b] = spot.color.map(f32::sqrt);
                let what = if open { 0. } else { spot.what };
                for (to, v) in self.pixels[to..].iter_mut().zip([r, g, b, what]) {
                    *to = (255. * v).round() as u8;
                }
            }
            return true;
        }
        self.sitter = None;
        true
    }
}

/// Where one sees through a building from the side, as through a gate: nothing is there, but
/// something is above it and on both sides.
fn open(spots: &[Spot]) -> Vec<bool> {
    let empty = |i: usize| spots[i].near == f32::MIN;
    let mut open = vec![false; spots.len()];
    let mut above = [false; SIDE];
    for row in (0..SIDE).rev().map(|v| v * SIDE..(v + 1) * SIDE) {
        let first = row.clone().find(|&i| !empty(i));
        let last = row.clone().rfind(|&i| !empty(i));
        for i in row.clone() {
            let under = &mut above[i % SIDE];
            *under |= !empty(i);
            // Not where only some corner was missed.
            let wide = (i.max(row.start + 1) - 1..=(i + 1).min(row.end - 1)).all(empty);
            open[i] = *under && wide && first < Some(i) && Some(i) < last;
        }
    }
    open
}

/// Less light arrives between two things that stand out, as in windows and between columns, and
/// below what does, as under eaves. A pixel is `size` wide (m).
fn shade(spots: &mut [Spot], size: f32) {
    let far = (1. / size) as isize;
    let depths: Vec<_> = spots.iter().map(|spot| spot.near).collect();
    let side = SIDE as isize;
    for (i, spot) in spots.iter_mut().enumerate() {
        let [x, y] = [i % SIDE, i / SIDE].map(|v| v as isize);
        let nearest = |[to_x, to_y]: [isize; 2]| {
            let line = (1..=far).map(|k| [x + k * to_x, y + k * to_y]);
            let inside = line.filter(|at| at.iter().all(|v| (0..side).contains(v)));
            let depths = inside.map(|[x, y]| depths[(x + side * y) as usize]);
            depths.fold(f32::MIN, f32::max)
        };
        let beside = nearest([-1, 0]).min(nearest([1, 0]));
        let deep = (beside.max(nearest([0, 1])) - spot.near) / 1.2;
        spot.color = spot.color.map(|v| v * (1. - 0.6 * deep.clamp(0., 1.)));
    }
}

/// Where a picture shows nothing it goes on as at the edge of the building, for smaller ones
/// are made of it.
fn spread(spots: &mut [Spot]) {
    for _ in 0..12 {
        let last = spots.to_vec();
        for (i, spot) in spots.iter_mut().enumerate() {
            if spot.near > f32::MIN {
                continue;
            }
            let beside = [
                (i % SIDE > 0).then(|| i - 1),
                (i % SIDE + 1 < SIDE).then(|| i + 1),
                i.checked_sub(SIDE),
                (i + SIDE < SIDE * SIDE).then(|| i + SIDE),
            ];
            let beside = beside.into_iter().flatten().map(|i| last[i]);
            if let Some(next) = beside.max_by(|a, b| a.near.total_cmp(&b.near)) {
                *spot = next;
            }
        }
    }
}

type Place = [usize; 2];

fn middle(a: Place, b: Place) -> Option<Place> {
    let sum = [a[0] + b[0], a[1] + b[1]];
    sum.iter()
        .all(|v| v.is_multiple_of(2))
        .then(|| sum.map(|v| v / 2))
}

/// Few triangles that nowhere miss a height by more than `most`, after "Right-Triangulated
/// Irregular Networks" by Evans, Kirkpatrick and Townsend. Each is halved from the middle of
/// its longest side on.
fn cut(cells: &[f32], most: f32) -> Shape {
    const ROW: usize = CELLS + 1;
    let height = |[x, y]: Place| {
        let near = |v: usize| v.saturating_sub(1)..=v.min(CELLS - 1);
        let cells = near(y).flat_map(|j| near(x).map(move |i| cells[i + CELLS * j]));
        cells.fold(0., f32::max)
    };
    let heights: Vec<f32> = (0..ROW * ROW).map(|i| height([i % ROW, i / ROW])).collect();
    let index = |[x, y]: Place| x + ROW * y;

    let whole = [
        [[0, 0], [CELLS, CELLS], [CELLS, 0]],
        [[CELLS, CELLS], [0, 0], [0, CELLS]],
    ];
    let mut all = whole.to_vec();
    let mut i = 0;
    while let Some(&[a, b, c]) = all.get(i) {
        if let Some(m) = middle(a, b) {
            all.extend([[c, a, m], [b, c, m]]);
        }
        i += 1;
    }
    // From the smallest on. If one is halved, then so is the one on the other side of the cut.
    let mut errors = vec![0_f32; ROW * ROW];
    for &[a, b, c] in all.iter().rev() {
        let Some(m) = middle(a, b) else {
            continue;
        };
        let mean = 0.5 * (heights[index(a)] + heights[index(b)]);
        let halves = [middle(c, a), middle(b, c)].into_iter().flatten();
        let error = halves.fold((heights[index(m)] - mean).abs(), |error, half| {
            error.max(errors[index(half)])
        });
        errors[index(m)] = errors[index(m)].max(error);
    }

    let mut shape = Shape::default();
    let mut known = vec![u32::MAX; ROW * ROW];
    let mut left = whole.to_vec();
    while let Some(face) = left.pop() {
        let [a, b, c] = face;
        if let Some(m) = middle(a, b).filter(|&m| errors[index(m)] > most) {
            left.extend([[c, a, m], [b, c, m]]);
            continue;
        }
        if face.iter().all(|&p| heights[index(p)] < 0.02) {
            continue;
        }
        for p in face {
            let at = &mut known[index(p)];
            if *at == u32::MAX {
                *at = shape.positions.len() as u32 / 3;
                let [x, y] = p.map(|v| v as f32);
                shape.positions.extend([x, heights[index(p)], y]);
            }
            shape.indices.push(*at);
        }
    }
    shape
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each edge has a face on both sides, but for those on the grass.
    fn assert_closed(shape: &Shape) {
        let points = shape.positions.as_chunks::<3>().0;
        let mut edges = std::collections::HashMap::new();
        for face in shape.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let [a, b] = [face[k], face[(k + 1) % 3]];
                *edges.entry([a.min(b), a.max(b)]).or_insert(0) += 1;
            }
        }
        for (edge, count) in edges {
            let ends = edge.map(|i| points[i as usize]);
            assert!(
                count == 2 || ends.iter().all(|p| p[1] < 0.02),
                "{ends:?} {count}"
            );
        }
    }

    #[test]
    fn a_roof_takes_few_triangles_and_no_crack_opens_in_it() {
        // A gable of 40 x 20 cells, with a chimney.
        let cells: Vec<f32> = (0..CELLS * CELLS)
            .map(|i| {
                let [x, y] = [i % CELLS, i / CELLS].map(|v| v as f32);
                if (30.0..33.).contains(&x) && (25.0..28.).contains(&y) {
                    9.
                } else if (12.0..52.).contains(&x) && (22.0..42.).contains(&y) {
                    7. - 0.3 * (y - 31.5).abs()
                } else {
                    0.
                }
            })
            .collect();
        let shape = cut(&cells, 0.2);
        assert!(
            shape.indices.len() < 3 * 1600,
            "{}",
            shape.indices.len() / 3
        );
        let points = shape.positions.as_chunks::<3>().0;
        assert!(points.iter().any(|p| p[1] == 9.));
        assert_closed(&shape);
    }

    #[test]
    fn every_building_is_painted_from_all_sides() {
        let mut album = Album::default();
        while album.paint() {}
        assert_eq!(album.shapes.len(), KINDS.len());
        for (row, (what, shape)) in KINDS.iter().zip(&album.shapes).enumerate() {
            let count = shape.indices.len() / 3;
            assert!(
                (100..9000).contains(&count),
                "{what:?} has {count} triangles"
            );
            let points = shape.positions.as_chunks::<3>().0;
            assert_closed(shape);
            let top = points.iter().fold(0_f32, |top, p| top.max(p[1]));
            assert!((top - shape.tall).abs() < 0.1, "{what:?} {top}");
            assert!(points
                .iter()
                .all(|p| p[0].abs() <= shape.reach && p[2].abs() <= shape.reach));
            for view in 0..VIEWS {
                // Low in the middle of each side something stands.
                let up = if view == 0 { SIDE / 2 } else { SIDE / 5 };
                let across = view * SIDE + SIDE / 2;
                let at = 4 * (across + SHEET[0] * (row * SIDE + up));
                // But for the yard of a castle, seen from above.
                let open = *what == Building::Castle && view == 0;
                assert!(
                    open || album.pixels[at..at + 3].iter().any(|&v| v > 20),
                    "{what:?} {view}"
                );
            }
        }
        // One sees through the gate of the castle.
        let row = KINDS.iter().position(|&kind| kind == Building::Castle);
        let row = row.unwrap() * SIDE * SHEET[0];
        let castle = &album.pixels[4 * row..4 * (row + SIDE * SHEET[0])];
        let through = castle.as_chunks::<4>().0.iter().filter(|p| p[3] == 0);
        let through = through.count();
        assert!((100..6000).contains(&through), "{through}");
        // The boards of the house can be painted, and one can see that it has windows.
        let house = KINDS.iter().position(|it| matches!(it, Building::House(_)));
        let row = house.unwrap();
        let side = (0..SIDE * SIDE).map(|i| {
            let at = 4 * (2 * SIDE + i % SIDE + SHEET[0] * (row * SIDE + i / SIDE));
            &album.pixels[at..at + 4]
        });
        let (mut boards, mut glass) = (0, 0);
        for pixel in side {
            boards += usize::from(pixel[3] == 96 && pixel[0] == pixel[2]);
            glass += usize::from(pixel[3] == 255);
        }
        assert!(boards > 3000 && glass > 60, "{boards} {glass}");
        // So can its door and its shutters, and its shingles but not its chimney.
        let count = |view: usize, is: fn(&[u8]) -> bool| {
            let at = |i| 4 * (view * SIDE + i % SIDE + SHEET[0] * (row * SIDE + i / SIDE));
            let pixels = (0..SIDE * SIDE).map(|i| &album.pixels[at(i)..at(i) + 4]);
            pixels.filter(|pixel| is(pixel)).count()
        };
        let doors = count(1, |p| p[0] == 0 && p[2] > 100);
        let [shingles, others] = [
            count(0, |p| p[3] == 96),
            count(0, |p| p[3] == 128 && p[0] > 100),
        ];
        assert!(
            doors > 300 && shingles > 9000 && others > 20,
            "{doors} {shingles} {others}"
        );
    }
}
