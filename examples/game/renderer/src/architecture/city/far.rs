//! A block as it is seen from afar: its walls, with a window drawn on each bay, and its roofs.
use super::facade::{Bay, Style};
use super::street::Slopes;
use super::*;

/// The corners of its faces, in the metres of its room with the height in the middle.
#[derive(Default)]
pub(crate) struct Far {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    /// Where that is on the window of a bay, which reaches from -1 to 1 and from 0 to 1.
    pub uv: Vec<f32>,
    /// Whether there is a window, and how bright it is in the evening.
    pub panes: Vec<f32>,
    pub indices: Vec<u32>,
}

/// As in `render/ruin/street.wgsl`, `laid.wgsl`, `roofing.wgsl` and `ashlar.wgsl`, on average.
const COATS: [Color; 6] = [
    [0.55, 0.42, 0.25],
    [0.61, 0.55, 0.43],
    [0.40, 0.42, 0.33],
    [0.39, 0.41, 0.40],
    [0.63, 0.50, 0.30],
    [0.54, 0.35, 0.26],
];
const BRICKS: Color = [0.300, 0.215, 0.170];
const STONES: Color = [0.44, 0.405, 0.33];
const SLATES: Color = [0.125, 0.135, 0.145];
const TILES: Color = [0.36, 0.20, 0.13];
const TIMBER: Color = [0.13, 0.10, 0.075];
const PATINA: Color = [0.16, 0.33, 0.28];

fn wall(b: &Building, ground: bool, district: District) -> Color {
    let coat = COATS[usize::from(district.limewash(b.key))];
    match Style::of(b) {
        Style::Ashlar => STONES,
        Style::Timbered if !ground => coat.map(|v| 0.8 * v + 0.016),
        Style::Render | Style::Timbered => coat,
        Style::Brick => {
            let clay = match (own(b) * 7.3).fract() {
                k if k < 0.45 => [1.32, 0.90, 0.76],
                k if k > 0.70 => [1.30, 1.50, 1.30],
                _ => [1.10, 1.02, 0.96],
            };
            std::array::from_fn(|k| BRICKS[k] * clay[k])
        }
    }
}

fn painted(color: u8) -> Color {
    match color {
        2 => [0.31, 0.10, 0.11],
        3 => [0.082, 0.128, 0.168],
        11 => [0.035, 0.085, 0.060],
        12 => [0.480, 0.270, 0.075],
        13 => [0.035, 0.036, 0.040],
        _ => [0.130, 0.140, 0.070],
    }
}

impl Far {
    fn face(
        &mut self,
        b: &Building,
        corners: [Point; 4],
        color: Color,
        bay: ([[f32; 2]; 4], [f32; 2]),
    ) {
        let corners = corners.map(|[x, up, z]| {
            let [x, y] = b.point(x, z);
            [x, up, y]
        });
        let [p, q, r, s] = corners;
        // Of its diagonals, since two corners of a roof may be one.
        let [a, c]: [Point; 2] =
            [[p, r], [q, s]].map(|[a, c]| std::array::from_fn(|k| c[k] - a[k]));
        let mut normal: Point = std::array::from_fn(|k| {
            let (i, j) = ((k + 1) % 3, (k + 2) % 3);
            a[i] * c[j] - a[j] * c[i]
        });
        let long = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
        // Away from the middle of the house.
        let out: f32 = (0..3)
            .map(|k| normal[k] * (p[k] - [b.center[0], 0.5 * b.roof(), b.center[1]][k]))
            .sum();
        normal = normal.map(|v| v / long * out.signum());
        let start = self.positions.len() as u32 / 3;
        for (at, uv) in corners.iter().zip(bay.0) {
            self.positions.extend(at);
            self.normals.extend(normal);
            self.colors.extend(color);
            self.uv.extend(uv);
            self.panes.extend(bay.1);
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|k| start + k));
    }

    fn plain(&mut self, b: &Building, corners: [Point; 4], color: Color) {
        self.face(b, corners, color, ([[0.; 2]; 4], [0.; 2]));
    }

    /// What stands on a ring, up to the next one.
    fn around(&mut self, b: &Building, foot: [Point; 4], cap: [Point; 4], color: Color) {
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.plain(b, [foot[i], cap[i], cap[j], foot[j]], color);
        }
    }

    fn walls(&mut self, b: &Building, damage: &Damage, district: District) {
        b.parts(|part, p| {
            let Part::Wall { side, door } = part else {
                return;
            };
            let level = city::level(p.member);
            if !b.standing(damage, level) || damage.grade(p.member) == 3 {
                return;
            }
            let (ends, out) = match side {
                0 => ([p.x0, p.x1], b.depth),
                1 => ([p.y0, p.y1], b.width),
                2 => ([-p.x1, -p.x0], b.depth),
                _ => ([-p.y1, -p.y0], b.width),
            };
            // Those on the sides end where the others begin.
            let [a, c] = ends.map(|u: f32| {
                if side % 2 == 1 && u.abs() > b.depth - WALL - 0.01 {
                    b.depth.copysign(u)
                } else {
                    u
                }
            });
            let turned = Building {
                turn: (b.turn + side) % 4,
                ..*b
            };
            let corners = [[a, p.base], [a, p.top], [c, p.top], [c, p.base]];
            let corners = corners.map(|[u, up]| [u, up, -out]);
            let bay = match Bay::of(b, p.member, side, door, ends).hole() {
                None => ([[0.; 2]; 4], [0.; 2]),
                Some([share, sill, lintel]) => {
                    let [low, top] = [0., 1.].map(|v| (v - sill) / (lintel - sill));
                    let u = 1. / share;
                    let own = grid::unit(grid::hash32(b.key ^ u32::from(p.member)));
                    let lit = (lit(b) >> level & 1) as f32 * (0.35 + 0.65 * own);
                    ([[-u, low], [-u, top], [u, top], [u, low]], [1., lit])
                }
            };
            self.face(&turned, corners, wall(b, level == 0, district), bay);
        });
    }

    /// What goes around the house before the joists of each floor, and the eaves.
    fn courses(&mut self, b: &Building, damage: &Damage, district: District) {
        for level in (0..=b.floors).filter(|&level| b.covered(damage, level)) {
            let (color, out) = match Style::of(b) {
                _ if level == b.floors => (painted(district.paint(b.key)), 0.17),
                Style::Timbered => (TIMBER, 0.05),
                Style::Brick if level > 0 => (wall(b, false, district), 0.05),
                _ => (STONES, 0.05),
            };
            let top = b.floor(level + 1);
            let [low, high] = [top - city::JOIST, top + 0.07]
                .map(|up| ring([0., up, 0.], b.width + out, b.depth + out));
            self.around(b, low, high, color);
        }
    }

    fn roof(&mut self, b: &Building, district: District) {
        let (w, d, h) = (b.width, b.depth, b.roof());
        if b.trade == Trade::Hall {
            self.around(
                b,
                ring([0., h, 0.], w, d),
                ring([0., h + 0.1, 0.], 4., 4.),
                STONES,
            );
            let dome = [
                (0.1, 4.),
                (1.1, 3.9),
                (1.2, 3.),
                (2.3, 2.9),
                (4., 2.4),
                (5.1, 1.7),
                (5.9, 0.6),
                (9.1, 0.05),
            ];
            for ends in dome.windows(2) {
                let [low, top] = [ends[0], ends[1]].map(|(up, r)| {
                    std::array::from_fn::<Point, 12, _>(|i| {
                        let (s, c) = (std::f32::consts::TAU * i as f32 / 12.).sin_cos();
                        [r * c, h + up, r * s]
                    })
                });
                for i in 0..12 {
                    let j = (i + 1) % 12;
                    self.plain(b, [low[i], top[i], top[j], low[j]], PATINA);
                }
            }
            return;
        }
        let Slopes {
            rise,
            gable,
            foot,
            cap,
        } = Slopes::of(b, district);
        let cover = if district.slate(b.key) { SLATES } else { TILES };
        for i in 0..4 {
            let j = (i + 1) % 4;
            let steep = gable && i % 2 == 0;
            let color = if steep {
                COATS[usize::from(district.limewash(b.key))]
            } else {
                cover
            };
            self.plain(b, [foot[i], cap[i], cap[j], foot[j]], color);
        }
        let stack = |up| ring([0.56 * w, up, 0.53 * d], 0.35, 0.3);
        let (low, top) = (stack(h), stack(h + rise + 0.54));
        self.around(b, low, top, BRICKS);
        self.plain(b, top, STONES);
    }
}

/// A block of a town, if there is one in this room.
pub(crate) fn block(seed: u32, room: (i32, i32), damage: &Damage) -> Option<Far> {
    let buildings = city::buildings(seed, room);
    if buildings.is_empty() {
        return None;
    }
    let district = District::at(seed, room);
    let mut far = Far::default();
    for b in &buildings {
        far.walls(b, damage, district);
        far.courses(b, damage, district);
        if b.covered(damage, b.floors) {
            far.roof(b, district);
        }
    }
    Some(far)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    #[test]
    fn the_distant_roofs_meet_the_street_ridges_in_the_same_material() {
        for room in [(20, -60), (20, -59), (20, -61), (19, -60), (21, -60)] {
            let district = District::at(DEFAULT_SEED, room);
            let far = block(DEFAULT_SEED, room, &Damage::default()).unwrap();
            let points = far.positions.as_chunks::<3>().0;
            let colors = far.colors.as_chunks::<3>().0;
            for b in city::buildings(DEFAULT_SEED, room) {
                if b.trade == Trade::Hall {
                    continue;
                }
                let cover = if district.slate(b.key) { SLATES } else { TILES };
                for [x, up, z] in Slopes::of(&b, district).cap {
                    let [x, z] = b.point(x, z);
                    assert!(
                        points
                            .iter()
                            .zip(colors)
                            .any(|(&p, &c)| p == [x, up, z] && c == cover),
                        "{room:?} lot {} at {:?}",
                        b.lot,
                        [x, up, z]
                    );
                }
            }
        }
    }

    #[test]
    fn a_far_block_is_small_and_stands_as_high_as_the_real_one() {
        let room = (20, -60);
        let far = block(DEFAULT_SEED, room, &Damage::default()).unwrap();
        let buildings = city::buildings(DEFAULT_SEED, room);
        assert!(
            far.indices.len() / 3 < 400 * buildings.len(),
            "{}",
            far.indices.len() / 3
        );
        let corners = far.positions.len() / 3;
        assert!(far.indices.iter().all(|&i| (i as usize) < corners));
        for (name, len, wide) in [
            ("normals", far.normals.len(), 3),
            ("colors", far.colors.len(), 3),
            ("uv", far.uv.len(), 2),
            ("panes", far.panes.len(), 2),
        ] {
            assert_eq!(len, wide * corners, "{name}");
        }
        let normals = far.normals.as_chunks::<3>().0;
        for (n, p) in normals.iter().zip(far.positions.as_chunks::<3>().0) {
            let long = n.iter().map(|v| v * v).sum::<f32>();
            assert!((long - 1.).abs() < 1e-3, "{n:?} at {p:?}");
        }
        let top = far
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .fold(0_f32, |top, p| top.max(p[1]));
        let roof = buildings.iter().fold(0_f32, |top, b| top.max(b.roof()));
        assert!((roof + 1.5..roof + 10.).contains(&top), "{top} {roof}");
        assert!(far
            .panes
            .as_chunks::<2>()
            .0
            .iter()
            .any(|p| p[0] == 1. && p[1] == 0.));
        assert!(block(DEFAULT_SEED, (0, 0), &Damage::default()).is_none());
    }
}
