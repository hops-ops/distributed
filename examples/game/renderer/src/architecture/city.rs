//! Street elevations, furnishings and roofs for a live city block. Members
//! come from the simulation in shop-local metres. The same member controls
//! collision, both faces of its wall, and anything fastened to the wall.
use super::{grid, tint, Architecture, Color, PitRoomContext, Point, Surface, GOLD};
use game_sim::mobpit::city::{self, Building, CitySolid, Damage, Part, Trade, DOOR, WALL};
use std::ops::Range;

mod fittings;
pub(crate) mod fixtures;
mod street;

#[derive(Clone, Default)]
pub(crate) struct State {
    pub damage: Damage,
    detail: Distance,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Distance {
    Interior,
    #[default]
    Street,
    Skyline,
}

impl State {
    pub(crate) fn near(&self) -> bool {
        self.detail == Distance::Interior
    }

    pub(super) fn skyline(&self) -> bool {
        self.detail == Distance::Skyline
    }

    /// Distance is to the closest point on the block. Overlap each
    /// threshold so reversing a metre doesn't rebuild the entire block.
    pub(crate) fn update_detail(&mut self, distance: f64) -> bool {
        let inside = if self.near() { 12. } else { 8. };
        let outside = if self.skyline() { 42. } else { 49. };
        let next = if distance < inside {
            Distance::Interior
        } else if distance > outside {
            Distance::Skyline
        } else {
            Distance::Street
        };
        let changed = next != self.detail;
        self.detail = next;
        changed
    }
}

// Mirrored in city.wgsl. The low three bits select a surface, the next two
// its condition. The fourth bank holds woven fabric and hanging signs.
pub(super) const BAYS: u8 = 128;
const BRICK: u8 = 0;
const SHOP: u8 = 1;
const HALL: u8 = 2;
const PLAIN: u8 = 3;
const LIME: u8 = 4;
const BOARDS: u8 = 5;
const TILES: u8 = 6;
const STOCK: u8 = 7;
const RUNNER: u8 = 24;
const STREET: u8 = BAYS | super::PAVEMENT;
const STONE: Color = [0.77, 0.65, 0.49];
const INK: Color = [0.053, 0.068, 0.072];
const WOOD: Color = [0.33, 0.158, 0.067];
const OAK: Color = [0.52, 0.279, 0.123];
const COPPER: Color = [0.087, 0.307, 0.27];
const LAMP: Color = [1., 0.53, 0.16];
const DYES: [Color; 6] = [
    [0.46, 0.056, 0.032],
    [0.061, 0.183, 0.29],
    [0.71, 0.32, 0.065],
    COPPER,
    [0.32, 0.05, 0.109],
    [0.182, 0.243, 0.073],
];

/// Centre of the hanging lantern, shared with the local light pool.
pub(crate) fn lamp_height(b: Building, level: u8) -> f32 {
    let drop = if b.trade == Trade::Hall && level == 0 {
        2.05
    } else {
        0.235
    };
    b.floor(level + 1) - city::JOIST - drop - 0.18
}

fn ring([x, y, z]: Point, w: f32, d: f32) -> [Point; 4] {
    [
        [x - w, y, z - d],
        [x + w, y, z - d],
        [x + w, y, z + d],
        [x - w, y, z + d],
    ]
}

fn slab(m: &mut Architecture, p: Point, [w, h, d]: Point, c: Color, s: Surface) {
    let bottom = ring(p, w * 0.5, d * 0.5);
    let top = bottom.map(|[x, y, z]| [x, y + h, z]);
    m.join_as(&bottom, &top, c, s);
    m.top_as(&top, c, s);
    if p[1] > 0.08 {
        m.face_as(&bottom, tint(c, 0.74), s);
    }
}

/// The plain grid view has the same cutouts but no fine architectural detail.
#[cfg(target_arch = "wasm32")]
pub(crate) fn boxes(parts: &[CitySolid], damage: &Damage) -> Architecture {
    let mut m = Architecture::default();
    for p in parts.iter().filter(|p| damage.stands(p.member)) {
        let color = if p.top - p.base > 1. { STONE } else { OAK };
        slab(
            &mut m,
            [(p.x0 + p.x1) * 0.5, p.base, (p.y0 + p.y1) * 0.5],
            [p.x1 - p.x0, p.top - p.base, p.y1 - p.y0],
            color,
            Surface::Masonry,
        );
    }
    m
}

struct Shop<'a> {
    m: &'a mut Architecture,
    trees: &'a mut Architecture,
    b: Building,
    state: &'a State,
    dye: Color,
    wall: Color,
    finish: &'a mut dyn FnMut(Range<usize>, u8),
}

impl Shop<'_> {
    fn point(&self, [x, h, z]: Point) -> Point {
        let [x, z] = self.b.point(x, z);
        [x, h, z]
    }
    fn block(&mut self, p: Point, mut size: Point, c: Color, s: Surface) {
        if self.b.turn % 2 == 1 {
            size.swap(0, 2);
        }
        slab(self.m, self.point(p), size, c, s);
    }
    fn beam(&mut self, a: Point, b: Point, r: f32, c: Color, s: Surface) {
        self.m
            .limb_as(self.point(a), self.point(b), [r; 2], c, 4, s);
    }
    fn panel<const N: usize>(&mut self, points: [Point; N], c: Color, s: Surface) {
        let face = points.map(|p| self.point(p));
        self.m.face_as(&face, c, s);
    }
    fn tag(&mut self, first: usize, role: u8, grade: u8) {
        (self.finish)(first..self.m.materials.len(), BAYS + role + 8 * grade);
    }
    fn glass(&mut self, pts: [Point; 4], color: Color, role: u8, grade: u8) {
        let first = self.m.materials.len();
        self.panel(pts, color, Surface::Masonry);
        self.tag(first, role, grade);
    }
    fn surface(&mut self, p: CitySolid, c: Color, s: Surface) {
        self.block(
            [(p.x0 + p.x1) * 0.5, p.base, (p.y0 + p.y1) * 0.5],
            [p.x1 - p.x0, p.top - p.base, p.y1 - p.y0],
            c,
            s,
        );
    }

    /// Turn a bay to the front elevation temporarily. These extents are
    /// exactly the collision box even for the two shortened side walls.
    fn wall(&mut self, p: CitySolid, side: u8, door: bool, grade: u8) {
        let (a, b, d) = match side {
            0 => (p.x0, p.x1, -p.y0),
            1 => (p.y0, p.y1, p.x1),
            2 => (-p.x1, -p.x0, p.y1),
            _ => (-p.y1, -p.y0, -p.x0),
        };
        let turn = self.b.turn;
        self.b.turn = (turn + side) % 4;
        let l = city::level(p.member);
        let (x, w, z, h, top) = ((a + b) * 0.5, b - a, -d, p.base, p.top);
        let back = z + WALL;
        let ground = l == 0;
        let hall = self.b.trade == Trade::Hall;
        let brick = self.b.key & 4 == 0;
        let role = if door {
            PLAIN
        } else if ground && hall {
            HALL
        } else if ground && side == 0 {
            SHOP
        } else if side % 2 == 1 && (p.member.is_multiple_of(3) || (ground && side == 1)) {
            PLAIN
        } else if brick || ground {
            BRICK
        } else {
            LIME
        };
        let wall = if ground && !hall {
            tint(self.wall, 0.79)
        } else {
            self.wall
        };
        if grade == 3 {
            // Torn headers, broken brick ends and timber sit on the surviving
            // deck, never in the opening at player height.
            if self.state.near() {
                self.breach(p, side, a, b, z);
            }
            if !door && !self.state.skyline() {
                self.rubble([x, h, z + 0.08], w, u32::from(p.member), Some(side));
            }
            self.b.turn = turn;
            return;
        }
        self.glass(
            [[a, h, z], [a, top, z], [b, top, z], [b, h, z]],
            wall,
            role,
            grade,
        );
        if self.state.skyline() {
            self.b.turn = turn;
            return;
        }
        if self.state.near() {
            self.glass(
                [[b, h, back], [b, top, back], [a, top, back], [a, h, back]],
                tint(STONE, 0.84),
                role,
                grade,
            );
        }
        if self.state.near() || !self.state.damage.bytes().is_empty() {
            // Jambs and soffits are visible through a doorway or a breach.
            for (x, z0, z1) in [(a, back, z), (b, z, back)] {
                self.panel(
                    [[x, h, z0], [x, top, z0], [x, top, z1], [x, h, z1]],
                    wall,
                    Surface::Masonry,
                );
            }
            if door {
                self.panel(
                    [[a, h, z], [b, h, z], [b, h, back], [a, h, back]],
                    WOOD,
                    Surface::Timber,
                );
            }
            if !self.b.covered(&self.state.damage, l) {
                self.panel(
                    [[a, top, back], [b, top, back], [b, top, z], [a, top, z]],
                    STONE,
                    Surface::Masonry,
                );
            }
        }
        if ground {
            if door {
                self.door(side == 0, z, top, hall);
            } else {
                self.block(
                    [x, 0., z],
                    [w, 0.36, 0.21],
                    tint(STONE, 0.61),
                    Surface::Masonry,
                );
                self.block(
                    [a + 0.09, 0.34, z],
                    [0.18, top - 0.34, 0.19],
                    if hall { STONE } else { WOOD },
                    Surface::Timber,
                );
                if self.state.near() {
                    self.block([x, 0.03, back], [w, 0.58, 0.09], WOOD, Surface::Timber);
                    self.block([x, 0.605, back], [w, 0.065, 0.16], OAK, Surface::Timber);
                    self.block(
                        [a + 0.08, 0., back],
                        [0.16, top, 0.15],
                        WOOD,
                        Surface::Timber,
                    );
                }
                if side == 0 && !hall {
                    self.canopy(a, b, z);
                    if self.state.near() && a.abs().max(b.abs()) > self.b.width - 0.02 {
                        self.goods(a, b, z);
                    }
                }
            }
        }
        if role != PLAIN {
            let (width, sill) = match role {
                SHOP => (0.81, 0.23),
                HALL => (0.61, 0.16),
                _ => (0.53, 0.245),
            };
            let y = h + (top - h) * sill;
            let sill_width = w * width + 0.16;
            if self.state.near() || side == 0 {
                self.block(
                    [x, y - 0.12, z - 0.063],
                    [sill_width, 0.119, 0.25],
                    STONE,
                    Surface::Masonry,
                );
            }
            if self.state.near() {
                self.block(
                    [x, y - 0.08, back + 0.045],
                    [sill_width, 0.08, 0.18],
                    OAK,
                    Surface::Timber,
                );
                let lintel = h
                    + (top - h)
                        * if role == HALL {
                            0.89
                        } else if role == SHOP {
                            0.85
                        } else {
                            0.818
                        };
                // A single sash sits on the street face. Connect the two
                // sides of the opening with a deep sill and curved reveals.
                let half = 0.5 * w * width;
                let arched = role == HALL || (role != SHOP && h < city::STOREY + 0.01);
                let rise = if arched {
                    0.5 * width * (lintel - y)
                } else {
                    0.
                };
                let spring = lintel - rise;
                let shade = tint(wall, 0.57);
                let mut reveal = |a: [f32; 2], b: [f32; 2]| {
                    self.panel(
                        [
                            [a[0], a[1], z],
                            [a[0], a[1], back],
                            [b[0], b[1], back],
                            [b[0], b[1], z],
                        ],
                        shade,
                        Surface::Masonry,
                    );
                };
                reveal([x - half, y], [x + half, y]);
                reveal([x - half, spring], [x - half, y]);
                reveal([x + half, y], [x + half, spring]);
                if arched {
                    let at = |i: f32| {
                        let (s, c) = (std::f32::consts::PI * i / 8.).sin_cos();
                        [x + half * c, spring + rise * s]
                    };
                    for i in 0..8 {
                        reveal(at(i as f32), at((i + 1) as f32));
                    }
                } else {
                    reveal([x + half, lintel], [x - half, lintel]);
                }
                let trim = if role == SHOP { INK } else { tint(STONE, 0.89) };
                self.block(
                    [x, lintel, z],
                    [sill_width, 0.11, 0.17],
                    trim,
                    Surface::Masonry,
                );
                for sign in [-1., 1.] {
                    let edge = x + sign * (sill_width * 0.5 - 0.045);
                    self.block(
                        [edge, y, z],
                        [0.09, lintel - y, 0.145],
                        trim,
                        Surface::Timber,
                    );
                    if l > 0 && self.b.key % 3 == 1 && side.is_multiple_of(2) && w > 1.85 {
                        let shutter = w * 0.125;
                        self.block(
                            [edge + sign * (shutter * 0.5 + 0.05), y + 0.035, z - 0.055],
                            [shutter, lintel - y - 0.09, 0.08],
                            tint(self.dye, 0.71),
                            Surface::Timber,
                        );
                    }
                }
            }
        }
        // Half-timbered houses and stone townhouses have different rhythms.
        if !ground && !brick && !hall && self.b.key & 8 != 0 {
            self.block(
                [a + 0.055, h, z],
                [0.11, top - h, 0.12],
                WOOD,
                Surface::Timber,
            );
            if self.state.near() && role == PLAIN {
                self.beam(
                    [a + 0.08, h, z - 0.03],
                    [b - 0.08, top, z - 0.03],
                    0.094,
                    WOOD,
                    Surface::Timber,
                );
            }
        }
        self.b.turn = turn;
    }

    fn assemble(&mut self) {
        let b = self.b;
        let damage = &self.state.damage;
        let near = self.state.near();
        b.parts(|part, p| {
            let grade = damage.grade(p.member);
            let level = city::level(p.member);
            if !b.standing(damage, level) {
                return;
            }
            if let Part::Wall { side, door } = part {
                self.wall(p, side, door, grade);
                return;
            }
            if grade == 3 {
                return;
            }
            let timber = tint(WOOD, 1. - 0.25 * f32::from(grade));
            match part {
                Part::Deck | Part::Gallery if near => {
                    let start = self.m.materials.len();
                    self.surface(p, OAK, Surface::Timber);
                    self.tag(start, BOARDS, grade);
                }
                Part::Stair if near => {
                    self.surface(p, timber, Surface::Timber);
                    self.block(
                        [(p.x0 + p.x1) * 0.5, p.top - 0.055, (p.y0 + p.y1) * 0.5],
                        [p.x1 - p.x0 + 0.035, 0.056, p.y1 - p.y0 + 0.044],
                        OAK,
                        Surface::Timber,
                    );
                    if (p.top - b.floor(level + 1)).abs() < 0.01
                        || (p.top - city::GALLERY).abs() < 0.01
                    {
                        let f = if p.top < 3. {
                            b.gallery_stair()
                        } else {
                            b.stair(level)
                        };
                        self.balustrade(f);
                    }
                }
                Part::Rail if near => self.rail(p, timber),
                Part::Settle if near => self.settle(p, timber),
                Part::Counter if near => self.counter(p, timber),
                Part::Partition if near => self.partition(p, timber),
                Part::Shelves if near => self.shelves(p, grade),
                Part::StreetTree if !self.state.skyline() => self.tree(p, grade),
                Part::Goods if near => self.stockpile(p, timber),
                _ => {}
            }
        });
        for l in 0..=b.floors {
            if !b.standing(damage, l) {
                self.rubble([0., b.floor(l), 0.], b.width * 1.86, b.key, None);
                break;
            }
            if near {
                self.floor(l);
            }
            if b.covered(damage, l) {
                let h = b.floor(l + 1);
                // Each deck has one skirt around its rim. A shallow lip
                // casts a real shadow across the row below.
                let trim = if l == 0 || b.key & 8 != 0 {
                    WOOD
                } else {
                    tint(STONE, 0.76)
                };
                let w = b.width + 0.105;
                let d = b.depth + 0.105;
                let bottom = ring([0., h - 0.219, 0.], w, d).map(|p| self.point(p));
                let top = bottom.map(|[x, _, z]| [x, h + 0.018, z]);
                self.m.join_as(&bottom, &top, trim, Surface::Timber);
                if !near {
                    self.m.top_as(&top, OAK, Surface::Timber);
                }
                if l == b.floors {
                    self.crown();
                }
            }
        }
    }
}

pub(super) fn build(
    m: &mut Architecture,
    trees: &mut Architecture,
    ctx: &PitRoomContext,
    state: &State,
    cuts: &game_sim::mobpit::earth::Excavation,
    mut finish: impl FnMut(Range<usize>, u8),
) {
    let first = m.materials.len();
    street::pave(m, cuts);
    finish(first..m.materials.len(), STREET);
    let buildings = city::buildings(ctx.seed, (ctx.x, ctx.y));
    if !state.skyline() && (ctx.x + ctx.y) % 2 == 0 {
        street::garlands(m, &buildings, &state.damage);
    }
    for b in buildings {
        let dye = match b.trade {
            Trade::Hall => [0.42, 0.036, 0.017],
            Trade::Books => COPPER,
            Trade::Inn => DYES[0],
            Trade::Cloth => DYES[(b.key as usize >> 8) % 6],
        };
        let wall = if b.trade == Trade::Hall {
            STONE
        } else if b.key & 4 == 0 {
            [
                [0.59, 0.212, 0.115],
                [0.57, 0.338, 0.191],
                [0.43, 0.215, 0.143],
            ][(b.key as usize >> 5) % 3]
        } else {
            [
                [0.76, 0.536, 0.31],
                [0.71, 0.64, 0.51],
                [0.45, 0.535, 0.427],
                [0.38, 0.474, 0.496],
                [0.91, 0.711, 0.436],
                [0.73, 0.417, 0.289],
            ][(b.key as usize >> 5) % 6]
        };
        Shop {
            m,
            trees,
            b,
            state,
            dye,
            wall,
            finish: &mut finish,
        }
        .assemble();
    }
}

/// Give both sides of each window a stable seed and a unit-square chart,
/// even after an earlier section of the same wall has been demolished.
pub(crate) fn charts(m: &Architecture, tags: &[u8], uv: &mut [f32], near: bool) {
    let mut inside = false;
    let points = m.positions.as_chunks::<3>().0;
    let mut i = 0;
    while i < tags.len() {
        let tag = tags[i];
        if !(BAYS..STREET).contains(&tag)
            || (tag < BAYS + RUNNER && matches!(tag & 7, BOARDS | TILES))
        {
            i += 1;
            continue;
        }
        let [a, _, c, _] = points[i..i + 4] else {
            unreachable!()
        };
        // Seed a sash by its station along the elevation. Across the
        // thickness of a wall only its normal coordinate changes. Lower
        // floors have arched heads, upper floors have level lintels.
        let along_x = (a[0] - c[0]).abs() > 0.01;
        let k = if along_x { 0 } else { 2 };
        let tile = grid::mix(
            71,
            (a[1] * 5.) as u32,
            ((a[k] + c[k]) * 3.).round() as i32,
            k as i32,
        ) % 128;
        let arch = a[1] < city::STOREY + 0.01;
        let u = 2. * (tile + u32::from(arch) * 128) as f32;
        // Wall faces come in exterior/interior pairs at high detail.
        // Reverse the interior chart and mark it with a negative u so
        // its plaster opening won't draw a second set of glazing bars.
        let wall = tag < BAYS + RUNNER && tag & 7 <= LIME;
        let paired = near && wall;
        let mut chart = if paired && inside {
            [-u - 1., 0., -u - 1., 1., -u, 1., -u, 0.]
        } else if tag == BAYS + RUNNER && a[1] == c[1] {
            [u, 0., u + 1., 0., u + 1., 1., u, 1.]
        } else {
            [u, 0., u, 1., u + 1., 1., u + 1., 0.]
        };
        // The depth pass only has UVs. Put each wall profile in a
        // separate strip above the metre-scale charts of ordinary meshes.
        if wall {
            for v in chart.iter_mut().skip(1).step_by(2) {
                *v += 128. + 2. * f32::from(tag & 7);
            }
        }
        inside ^= paired;
        uv[i * 2..i * 2 + 8].copy_from_slice(&chart);
        i += 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{living::Sites, pit_room, terrain, DEFAULT_SEED};

    fn street(ctx: PitRoomContext, state: State) -> (Architecture, Vec<u8>) {
        let layout = pit_room(&ctx);
        let bed = terrain(&ctx);
        let sites = Sites::new(&ctx, &layout, &bed);
        let mut plan = super::super::settlement_plan(&ctx, &layout, &bed, &sites, false);
        plan.city = state;
        let (mesh, tags, _) = super::super::finish_parts(&ctx, &layout, &bed, &plan, None, None);
        let mut uv = super::super::facade_uv(&mesh);
        charts(&mesh, &tags, &mut uv, plan.city.near());
        assert!(mesh.positions.iter().chain(&uv).all(|x| x.is_finite()));
        assert_eq!(tags.len(), mesh.materials.len());
        assert_eq!(tags.iter().filter(|&&t| t == STREET).count(), 4);
        for (i, &tag) in tags.iter().enumerate() {
            if (BAYS..STREET).contains(&tag) && !matches!(tag & 7, BOARDS | TILES) {
                assert_eq!(uv[2 * i].fract(), 0.);
                let v = if tag < BAYS + RUNNER && tag & 7 <= LIME {
                    uv[2 * i + 1] - 128. - 2. * f32::from(tag & 7)
                } else {
                    uv[2 * i + 1]
                };
                assert!(matches!(v, 0.0 | 1.0));
            }
        }
        (mesh, tags)
    }

    #[test]
    fn the_paving_ends_at_the_disturbed_soil() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        assert!(room.excavate([0., 0., 0.]));
        let mut mesh = Architecture::default();
        street::pave(&mut mesh, room.cuts());
        for i in 0..80 {
            for j in 0..80 {
                let [x, y] = [i, j].map(|k| k as f32 * 0.5 - 19.75);
                let paved = mesh.positions.as_chunks::<12>().0.iter().any(|q| {
                    let contains = |a, at| {
                        q.as_chunks::<3>().0.iter().any(|p| p[a] < at)
                            && q.as_chunks::<3>().0.iter().any(|p| p[a] > at)
                    };
                    contains(0, x) && contains(2, y)
                });
                assert_ne!(paved, room.cuts().disturbed(x, y));
            }
        }
    }

    #[test]
    fn each_bay_gets_an_exterior_and_a_matching_indoor_chart() {
        for (x, y) in [(20, -60), (21, -60), (22, -62)] {
            let ctx = PitRoomContext {
                x,
                y,
                seed: DEFAULT_SEED,
            };
            let mut bays = 0;
            for b in city::buildings(DEFAULT_SEED, (x, y)) {
                b.parts(|part, _| bays += usize::from(matches!(part, Part::Wall { .. })));
            }
            for detail in [Distance::Interior, Distance::Street, Distance::Skyline] {
                let near = detail == Distance::Interior;
                let (m, tags) = street(
                    ctx,
                    State {
                        detail,
                        ..Default::default()
                    },
                );
                let faces = tags
                    .iter()
                    .filter(|&&tag| (BAYS..=BAYS + LIME).contains(&tag))
                    .count();
                assert_eq!(faces, if near { bays * 8 } else { bays * 4 });
                if near {
                    let mut uv = vec![0.; tags.len() * 2];
                    charts(&m, &tags, &mut uv, true);
                    let windows = (0..tags.len())
                        .filter(|&i| (BAYS..=BAYS + LIME).contains(&tags[i]))
                        .step_by(4)
                        .map(|i| uv[2 * i])
                        .collect::<Vec<_>>();
                    for pair in windows.as_chunks::<2>().0 {
                        assert_eq!(pair[0], -pair[1] - 1., "glazing differs across the wall");
                    }
                }
                let triangles = m.indices.len() / 3;
                eprintln!("room {x}/{y}, {detail:?}: {triangles} triangles, {bays} bays");
                let budget = match detail {
                    Distance::Interior => 98_000,
                    Distance::Street => 23_000,
                    Distance::Skyline => 3_000,
                };
                assert!(triangles < budget);
                assert_eq!(tags.contains(&(BAYS + STOCK)), near);
            }
        }
    }

    #[test]
    fn street_trees_keep_out_of_the_houses() {
        let mut count = 0;
        for (x, y) in (18..=22).flat_map(|x| (-62..=-58).map(move |y| (x, y))) {
            let seed = DEFAULT_SEED;
            let ctx = PitRoomContext { x, y, seed };
            let [mut m, mut trees] = [(); 2].map(|()| Architecture::default());
            let (state, cuts) = Default::default();
            build(&mut m, &mut trees, &ctx, &state, &cuts, |_, _| {});
            count += trees.placements.len();
            for b in city::buildings(seed, (x, y)) {
                for v in trees.positions.as_chunks::<3>().0 {
                    let [across, along] = b.local(v[0], v[2]);
                    assert!(
                        v[1] > b.floor(b.floors + 1)
                            || across.abs() > b.width
                            || along.abs() > b.depth,
                        "{x}/{y}: {v:?}"
                    );
                }
            }
        }
        assert!(count > 25, "{count}");
    }

    #[test]
    fn small_reversals_dont_change_the_building_mesh() {
        let mut state = State::default();
        for (distance, changed, detail) in [
            (58., true, Distance::Skyline),
            (46., false, Distance::Skyline),
            (41., true, Distance::Street),
            (46., false, Distance::Street),
            (7., true, Distance::Interior),
            (10., false, Distance::Interior),
            (14., true, Distance::Street),
            (10., false, Distance::Street),
        ] {
            assert_eq!(state.update_detail(distance), changed);
            assert_eq!(state.detail, detail);
        }
    }

    #[test]
    fn debris_stops_on_the_surviving_floor_below_a_broken_deck() {
        let lots = city::buildings(DEFAULT_SEED, (20, -60));
        let b = *lots.iter().find(|b| b.trade == Trade::Hall).unwrap();
        let mut state = State {
            detail: Distance::Interior,
            ..Default::default()
        };
        let [x, z] = b.center;
        for _ in 0..3 {
            assert!(state.damage.strike(&lots, [x, z, b.floor(2) - 0.08], 2));
        }
        let mut m = Architecture::default();
        Shop {
            b,
            m: &mut m,
            trees: &mut Architecture::default(),
            state: &state,
            dye: COPPER,
            wall: STONE,
            finish: &mut |_, _| {},
        }
        .rubble([0., b.floor(2), 0.], b.width * 1.86, b.key, None);
        let heights = m.positions.iter().skip(1).step_by(3).copied();
        assert!(heights.clone().any(|h| h > b.floor(1)));
        assert!(heights.clone().all(|h| h < b.floor(1) + 0.5));
        // Some fragments fall on through the open stairwell.
        assert!(heights.into_iter().any(|h| h < b.floor(1) - 0.5));
    }

    #[test]
    fn one_opening_removes_both_faces_and_its_trim() {
        let ctx = PitRoomContext {
            x: 20,
            y: -60,
            seed: DEFAULT_SEED,
        };
        let mut state = State {
            detail: Distance::Interior,
            ..Default::default()
        };
        let lots = city::buildings(ctx.seed, (ctx.x, ctx.y));
        let hall = lots.iter().find(|b| b.trade == Trade::Hall).unwrap();
        let (_, whole) = street(ctx, state.clone());
        let count = |tags: &[u8]| tags.iter().filter(|&&t| t == BAYS + HALL).count();
        let [x, y] = hall.point(-2.15, -hall.depth);
        assert!(state.damage.strike(&lots, [x, y, 1.3], 1));
        let (_, cracked) = street(ctx, state.clone());
        assert_eq!(cracked.iter().filter(|&&t| t == BAYS + HALL + 8).count(), 8);
        assert!(state.damage.strike(&lots, [x, y, 1.3], 2));
        let (breached, gone) = street(ctx, state);
        assert_eq!(count(&whole) - count(&gone), 8);
        assert!(!gone.contains(&(BAYS + HALL + 8)));
        // Fractured brickwork stays at the two jambs and the header.
        // Both faces, the sill, trim and pane must leave headroom clear.
        let mut exposed = false;
        for &[u, h, v] in breached.positions.as_chunks::<3>().0 {
            if (v - y).abs() < 0.39 && (0.34..2.25).contains(&h) {
                assert!((u - x).abs() > 0.77, "blocked by {u} {h} {v}");
                exposed |= u < x && (u - x).abs() < 1.32;
            }
        }
        assert!(exposed);
    }
}
