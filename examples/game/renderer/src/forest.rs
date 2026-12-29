//! Trees as they are seen from afar: where they stand, and pictures of them that
//! are painted from the trees themselves.
use crate::architecture::{planted, site_key, tree_cover::crown_charts};
use distributed_game_world::architecture::{
    trees::{spray_uv, tree, Plant, SPRAY},
    Color, Mesh, Point, Surface,
};
use game_sim::{
    grid,
    mobpit::{drainage::dry_ground, pit_room, roads, wonders::wood, PitRoomContext},
};

/// What is painted, a row for each.
pub(crate) const KINDS: [Plant; 7] = [
    Plant::Ancient,
    Plant::Elm,
    Plant::Oak,
    Plant::Birch,
    Plant::Acacia,
    Plant::Pine,
    Plant::Spruce,
];
/// So many trees of each kind.
pub(crate) const LOOKS: usize = 2;
/// How far one looks down on each, in radians, as render/grove.wgsl has it.
pub(crate) const VIEWS: [f32; 3] = [0.05, 0.45, 0.95];
/// Pixels along a picture.
const SIDE: usize = 128;
pub(crate) const SHEET: [usize; 2] = [LOOKS * VIEWS.len() * SIDE, KINDS.len() * SIDE];

/// A tree, and the picture that shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tree {
    /// Its root in the room, with the height in the middle.
    pub root: Point,
    pub tall: f32,
    pub leaves: Color,
    pub row: usize,
    pub look: usize,
    /// A random number of its own.
    pub key: f32,
}

/// The trees of a room.
pub(crate) fn trees(ctx: &PitRoomContext) -> Vec<Tree> {
    let layout = pit_room(ctx);
    let room = (ctx.x, ctx.y);
    let (wood, ground) = (wood(ctx.seed, room), dry_ground(ctx.seed, room));
    let grown = roads::trees(ctx, &layout).into_iter().filter_map(|i| {
        let (o, key) = (&layout.obstacles[i], site_key(ctx, i));
        let plant = planted(wood, layout.biome, key);
        let (tall, leaves) = plant.stature(o.r, key);
        Some(Tree {
            root: [o.x, ground(o.x, o.y), o.y],
            tall,
            leaves,
            row: KINDS.iter().position(|&kind| kind == plant)?,
            look: (key >> 7) as usize % LOOKS,
            key: grid::unit(grid::hash32(key)),
        })
    });
    grown.collect()
}

/// Pictures of trees, each with its tree in the middle. A pixel holds how much of it is
/// wood if there are no leaves, how bright its leaves are, how much they look up, and how
/// much of it they hide. The middle two are multiplied by the last one.
pub(crate) struct Album {
    pub pixels: Vec<u8>,
    /// Half the side of each as a share of the height of its tree.
    pub half: [[f32; LOOKS]; KINDS.len()],
    painted: usize,
}

impl Default for Album {
    fn default() -> Self {
        Self {
            pixels: vec![0; 4 * SHEET[0] * SHEET[1]],
            half: [[0.; LOOKS]; _],
            painted: 0,
        }
    }
}

impl Album {
    /// Paint one more. That takes a few milliseconds. Says whether there was one.
    pub fn paint(&mut self) -> bool {
        let views = VIEWS.len();
        let (row, column) = (
            self.painted / (LOOKS * views),
            self.painted % (LOOKS * views),
        );
        let Some(&plant) = KINDS.get(row) else {
            return false;
        };
        let look = column / views;
        let sitter = Sitter::new(plant, 0x3a7 + look as u32);
        self.half[row][look] = sitter.half / sitter.tall;
        let place = [column * SIDE, row * SIDE];
        sitter.paint(VIEWS[column % views], &mut self.pixels, place);
        self.painted += 1;
        true
    }
}

/// Parts of a pixel along each side.
const PARTS: usize = 2;
const FINE: usize = PARTS * SIDE;

struct Sitter {
    mesh: Mesh,
    uv: Vec<f32>,
    /// The point that the leaves around each vertex turn away from.
    hearts: Vec<Point>,
    tall: f32,
    half: f32,
    /// Where the leaves are: the middle of the crown, and how far it reaches.
    crown: [Point; 2],
    /// How bright the outer leaves are.
    light: f32,
}

fn luma([r, g, b]: Color) -> f32 {
    0.21 * r + 0.72 * g + 0.07 * b
}

impl Sitter {
    fn new(plant: Plant, seed: u32) -> Self {
        const STEM: f32 = 0.65;
        let mut mesh = Mesh::default();
        tree(&mut mesh, plant, [0.; 3], STEM, seed);
        let (tall, leaves) = plant.stature(STEM, seed);
        let points = mesh.positions.as_chunks::<3>().0;
        let half = points.iter().fold(0_f32, |half, &[x, y, z]| {
            half.max(x.hypot(y - 0.5 * tall).hypot(z))
        });
        let (low, high) = points
            .iter()
            .zip(&mesh.materials)
            .filter(|(_, &material)| material == Surface::Foliage)
            .fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), (at, _)| {
                (
                    std::array::from_fn(|k| low[k].min(at[k])),
                    std::array::from_fn(|k| high[k].max(at[k])),
                )
            });
        let crown = [0.5, -0.5]
            .map(|sign: f32| std::array::from_fn(|k| 0.5 * high[k] + sign.signum() * 0.5 * low[k]));
        let [heights, places] = crown_charts(&mesh);
        let hearts = heights.as_chunks::<2>().0.iter();
        let hearts = hearts
            .zip(places.as_chunks::<2>().0)
            .map(|(&[y, _], &[x, z])| [x, y, z])
            .collect();
        Self {
            uv: spray_uv(&mesh),
            hearts,
            tall,
            half: 1.02 * half,
            crown,
            light: luma(leaves),
            mesh,
        }
    }

    /// How bright a leaf is, and whether there is one at that place of a spray.
    fn leaf([u, v]: [f32; 2]) -> Option<f32> {
        let number = (u / 8. + 0.5).floor();
        let across = u - 8. * number;
        // Leaves stand in tufts, and those along the shoots of the spray.
        let roll = |size: f32, salt: u32| {
            let cell = [across, v].map(|p| (p / size).floor() as i32);
            grid::unit(grid::mix(number as u32, salt, cell[0], cell[1]))
        };
        let along = (v / SPRAY[0]).clamp(0., 1.);
        let wide = 1.15 * (std::f32::consts::PI * (0.9 * along + 0.07).powf(0.78)).sin();
        let tuft = roll(0.42, 5);
        let there = across.abs() < wide.max(0.35) * (0.55 + 0.6 * tuft) && roll(0.17, 11) > 0.3;
        there.then(|| (0.25 * tuft + 0.75 * roll(0.17, 23)).clamp(0., 1.))
    }

    /// Whether a twig is at that place of a spray, as `lace` in render/wood/spray.wgsl has
    /// them: shoots leave its stem to both sides in turn.
    fn twig([u, v]: [f32; 2]) -> bool {
        let number = (u / 8. + 0.5).floor();
        let across = u - 8. * number;
        let roll = |a: i32, b: i32| grid::unit(grid::mix(number as u32, 31, a, b));
        let (out, side) = (across.abs(), i32::from(across > 0.));
        let foot = (v - 1.3 * out) / 0.6 + 0.5 * side as f32;
        let long = SPRAY[1] * roll(foot.floor() as i32, side);
        let off = 0.36 * (foot - foot.floor() - 0.5);
        roll(0, 2) > 0.5 && (out < 0.03 || off.abs() < 0.025 && out < long)
    }

    fn paint(&self, pitch: f32, pixels: &mut [u8], place: [usize; 2]) {
        let (sin, cos) = pitch.sin_cos();
        let scale = 0.5 * FINE as f32 / self.half;
        let middle = 0.5 * FINE as f32;
        // Across the picture, down it, and toward the eye.
        let seen = |[x, y, z]: Point| {
            let y = y - 0.5 * self.tall;
            let up = y * cos - z * sin;
            [middle + scale * x, middle - scale * up, y * sin + z * cos]
        };
        let positions = self.mesh.positions.as_chunks::<3>().0;
        let screen: Vec<_> = positions.iter().map(|&p| seen(p)).collect();
        // How near the wood is, and the leaves with their light and their face.
        let mut wood = vec![f32::MIN; FINE * FINE];
        let mut twigs = vec![false; FINE * FINE];
        let mut leaves = vec![[f32::MIN, 0., 0.]; FINE * FINE];
        for face in self.mesh.indices.as_chunks::<3>().0 {
            let face = face.map(|i| i as usize);
            let foliage = self.mesh.materials[face[0]] == Surface::Foliage;
            let [a, b, c] = face.map(|i| screen[i]);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-6 {
                continue;
            }
            let bounds = [0, 1].map(|k| {
                let (low, high) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
                (low.max(0.) as usize)..(high.ceil().max(0.) as usize).min(FINE)
            });
            let [columns, rows] = bounds;
            for y in rows {
                for x in columns.clone() {
                    let p = [x as f32 + 0.5, y as f32 + 0.5];
                    let edge = |a: Point, b: Point| {
                        ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / area
                    };
                    let share = [edge(b, c), edge(c, a), edge(a, b)];
                    if share.iter().any(|&w| w < 0.) {
                        continue;
                    }
                    let blend = |of: &dyn Fn(usize) -> f32| -> f32 {
                        (0..3).map(|k| share[k] * of(face[k])).sum()
                    };
                    let near = blend(&|i| screen[i][2]);
                    let at = x + y * FINE;
                    if !foliage {
                        wood[at] = wood[at].max(near);
                        continue;
                    }
                    let spot = [0, 1].map(|k| blend(&|i| self.uv[2 * i + k]));
                    twigs[at] |= Self::twig(spot);
                    if near <= leaves[at][0] {
                        continue;
                    }
                    let Some(tone) = Self::leaf(spot) else {
                        continue;
                    };
                    let color = [0, 1, 2].map(|k| blend(&|i| self.mesh.colors[3 * i + k]));
                    let point = [0, 1, 2].map(|k| blend(&|i| positions[i][k]));
                    let heart = [0, 1, 2].map(|k| blend(&|i| self.hearts[i][k]));
                    let out = [0, 1, 2].map(|k| point[k] - heart[k]);
                    let long = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-3);
                    // Between the tufts and under the crown little light arrives.
                    let deep = (0..3)
                        .map(|k| ((point[k] - self.crown[0][k]) / self.crown[1][k]).powi(2))
                        .sum::<f32>()
                        .sqrt();
                    let open = 0.45 + 0.55 * ((deep - 0.25) / 0.65).clamp(0., 1.);
                    let light = luma(color) / self.light * (0.45 + 1.35 * tone) * open;
                    leaves[at] = [near, light, out[1] / long];
                }
            }
        }
        for y in 0..SIDE {
            for x in 0..SIDE {
                let mut sum = [0.; 4];
                for part in 0..PARTS * PARTS {
                    let at = PARTS * x + part % PARTS + FINE * (PARTS * y + part / PARTS);
                    let (near, [leaf, light, up]) = (wood[at], leaves[at]);
                    // A twig is thinner than that part of a pixel.
                    sum[0] += if near > f32::MIN {
                        1.
                    } else {
                        0.3 * f32::from(twigs[at])
                    };
                    // Wood in front of the leaves hides them.
                    if leaf > near {
                        sum[1] += 0.5 * light;
                        sum[2] += 0.5 + 0.5 * up;
                        sum[3] += 1.;
                    }
                }
                let to = 4 * (place[0] + x + SHEET[0] * (place[1] + y));
                for (to, v) in pixels[to..to + 4].iter_mut().zip(sum) {
                    *to = (255. * v / (PARTS * PARTS) as f32).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{terrain, DEFAULT_SEED};

    #[test]
    fn far_trees_stand_where_a_room_grows_them() {
        let mut grown = 0;
        // Two meadows, a forest, an old wood, a mountain and two rooms with hills.
        for (x, y) in [(0, 0), (1, 1), (4, 1), (4, 0), (8, 0), (5, -6), (13, -11)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let (layout, ground) = (pit_room(&ctx), terrain(&ctx));
            let (_, _, mesh) = crate::architecture::build_living(&ctx, &layout, &ground, None);
            let real: Vec<_> = mesh
                .placements
                .iter()
                .filter(|tree| tree.plant.is_some_and(|plant| KINDS.contains(&plant)))
                .collect();
            let far = trees(&ctx);
            assert_eq!(far.len(), real.len(), "{x}.{y}");
            for (far, real) in far.iter().zip(real) {
                assert_eq!([far.root[0], far.root[2]], real.center);
                assert!((far.root[1] - real.elevation).abs() < 0.05, "{x}.{y}");
                assert_eq!(Some(KINDS[far.row]), real.plant);
                let top = real.vertices.clone().map(|i| mesh.positions[3 * i + 1]);
                let tall = top.fold(0., f32::max) - real.elevation;
                assert!((tall / far.tall - 1.).abs() < 0.15, "{tall} {}", far.tall);
                grown += 1;
            }
        }
        assert!(grown > 20);
    }

    #[test]
    fn each_picture_shows_a_whole_tree() {
        let mut album = Album::default();
        while album.paint() {}
        let at = |x: usize, y: usize, k: usize| album.pixels[4 * (x + y * SHEET[0]) + k];
        for row in 0..KINDS.len() {
            for column in 0..SHEET[0] / SIDE {
                let (x, y) = (column * SIDE, row * SIDE);
                let inside = |k| {
                    let all = (0..SIDE * SIDE).map(|i| at(x + i % SIDE, y + i / SIDE, k));
                    all.map(f64::from).sum::<f64>() / (255 * SIDE * SIDE) as f64
                };
                assert!(inside(0) > 0.004, "wood {row} {column}");
                assert!((0.02..0.5).contains(&inside(3)), "leaves {row} {column}");
                for i in 0..SIDE {
                    for [u, v] in [[i, 0], [i, SIDE - 1], [0, i], [SIDE - 1, i]] {
                        assert_eq!(at(x + u, y + v, 3), 0, "cut off {row} {column}");
                    }
                }
            }
        }
    }
}
