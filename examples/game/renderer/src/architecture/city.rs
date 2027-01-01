//! Street elevations, furnishings and roofs for a live city block. Members
//! come from the simulation in shop-local metres. The same member controls
//! collision, both faces of its wall, and anything fastened to the wall.
use super::{grid, tint, Architecture, Color, PitRoomContext, Point, Surface};
use distributed_game_world::architecture::GOLD;
use game_sim::mobpit::city::{self, Building, CitySolid, Damage, Part, Trade, DOOR, WALL};
use std::ops::Range;

mod daylight;
mod district;
use district::District;
mod facade;
pub(crate) mod far;
mod fittings;
pub(crate) mod fixtures;
pub(crate) mod probes;
mod signs;
mod street;
mod works;
mod wreck;

#[cfg(target_arch = "wasm32")]
pub(crate) use daylight::light;
use facade::Style;
pub(crate) use street::lights;
use works::{of, Of};
pub(crate) use works::{Lamp, Works};

/// A probe can be above the highest surviving ceiling even when its
/// horizontal position is inside a shop. Use actual deck heights, including
/// the Hall's gallery, independently of the player's current storey.
pub(crate) fn covered_at(
    buildings: &[Building],
    damage: &Damage,
    [east, north, height]: [f32; 3],
) -> bool {
    buildings.iter().any(|&b| {
        let [x, y] = b.local(east, north);
        x.abs() < b.width
            && y.abs() < b.depth
            && (0..=b.floors)
                .rev()
                .any(|level| height < b.floor(level + 1) && b.covered(damage, level))
    })
}

#[derive(Clone, Default)]
pub(crate) struct State {
    pub damage: Damage,
    detail: Distance,
    winter: bool,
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
    pub(crate) fn update(&mut self, distance: f64, winter: bool) -> bool {
        let inside = if self.near() { 12. } else { 8. };
        let outside = if self.skyline() { 42. } else { 49. };
        let next = if distance < inside {
            Distance::Interior
        } else if distance > outside {
            Distance::Skyline
        } else {
            Distance::Street
        };
        let changed = next != self.detail || winter != self.winter;
        (self.detail, self.winter) = (next, winter);
        changed
    }
}

// Mirrored in city.wgsl. The low three bits select a surface, the next two
// its condition. The fourth bank holds woven fabric and hanging signs.
pub(super) const BAYS: u8 = 128;
const STOCK: u8 = 7;
const RUNNER: u8 = 24;
const STREET: u8 = BAYS | super::PAVEMENT;
const STONE: Color = [0.77, 0.65, 0.49];
const INK: Color = [0.053, 0.068, 0.072];
#[cfg(target_arch = "wasm32")]
const OAK: Color = [0.52, 0.279, 0.123];
const COPPER: Color = [0.087, 0.307, 0.27];
const LAMP: Color = [0.80, 0.74, 0.62];
const DYES: [Color; 6] = [
    [0.46, 0.056, 0.032],
    [0.061, 0.183, 0.29],
    [0.71, 0.32, 0.065],
    COPPER,
    [0.32, 0.05, 0.109],
    [0.182, 0.243, 0.073],
];

/// Centre of the hanging lantern.
fn lamp_height(b: Building, level: u8) -> f32 {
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
pub(crate) fn boxes(ctx: &PitRoomContext, parts: &[CitySolid], damage: &Damage) -> Architecture {
    let mut m = Architecture::default();
    let mut heaps = Vec::new();
    if !parts.is_empty() && !damage.bytes().is_empty() {
        for b in city::buildings(ctx.seed, (ctx.x, ctx.y)) {
            b.debris(damage, |p| heaps.push(b.world(p)));
        }
    }
    for p in parts
        .iter()
        .chain(&heaps)
        .filter(|p| damage.stands(p.member))
    {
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
    /// What is woven, grows or glows. All else is built.
    m: &'a mut Architecture,
    trees: &'a mut Architecture,
    works: &'a mut Works,
    b: Building,
    district: District,
    state: &'a State,
    dye: Color,
    style: Style,
    /// Its own number, for what no two houses have alike.
    tone: f32,
    /// The colour of its render, and the paint of its joinery.
    coat: u8,
    paint: u8,
    quoins: bool,
    shutters: bool,
    awning: bool,
    /// The dye of its awning.
    stripe: u8,
    finish: &'a mut dyn FnMut(Range<usize>, u8),
}

impl Shop<'_> {
    fn point(&self, [x, h, z]: Point) -> Point {
        let [x, z] = self.b.point(x, z);
        [x, h, z]
    }
    /// A piece that stands on `p`, with the sides of it that are `shown`.
    fn piece(
        &mut self,
        [x, h, z]: Point,
        size: Point,
        of: Of,
        shown: impl Fn(usize, bool) -> bool,
    ) {
        let middle = self.point([x, h + 0.5 * size[1], z]);
        let axes = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|a| self.way(a));
        let half = size.map(|v| 0.5 * v);
        self.works.block(middle, half, axes, of, 0., shown);
    }
    fn block(&mut self, p: Point, size: Point, of: Of) {
        self.piece(p, size, of, |axis, far| axis != 1 || far || p[1] > 0.08);
    }
    fn beam(&mut self, a: Point, b: Point, thick: f32, of: Of) {
        let (a, b) = (self.point(a), self.point(b));
        self.works.beam(a, b, thick, of);
    }
    fn turn(&mut self, foot: Point, profile: &[[f32; 2]], sides: usize, of: Of) {
        let foot = self.point(foot);
        self.works.turned(foot, profile, sides, of);
    }
    fn cloth(&mut self, p: Point, mut size: Point, c: Color) {
        if self.b.turn % 2 == 1 {
            size.swap(0, 2);
        }
        slab(self.m, self.point(p), size, c, Surface::Fabric);
    }
    fn panel<const N: usize>(&mut self, points: [Point; N], c: Color, s: Surface) {
        let face = points.map(|p| self.point(p));
        self.m.face_as(&face, c, s);
    }
    fn tag(&mut self, first: usize, role: u8, grade: u8) {
        (self.finish)(first..self.m.materials.len(), BAYS + role + 8 * grade);
    }
    fn solid(&mut self, p: CitySolid, of: Of) {
        self.block(
            [(p.x0 + p.x1) * 0.5, p.base, (p.y0 + p.y1) * 0.5],
            [p.x1 - p.x0, p.top - p.base, p.y1 - p.y0],
            of,
        );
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
            match part {
                Part::Deck | Part::Gallery if near => self.solid(p, of::FLOOR),
                Part::Stair if near => {
                    let mid = [(p.x0 + p.x1) * 0.5, p.base, (p.y0 + p.y1) * 0.5];
                    // The solid top is completely concealed by its tread.
                    self.piece(
                        mid,
                        [p.x1 - p.x0, p.top - p.base, p.y1 - p.y0],
                        of::WOOD,
                        |axis, far| axis != 1 || !far,
                    );
                    self.block(
                        [(p.x0 + p.x1) * 0.5, p.top - 0.055, (p.y0 + p.y1) * 0.5],
                        [p.x1 - p.x0 + 0.035, 0.056, p.y1 - p.y0 + 0.044],
                        of::BOARD,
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
                Part::Rail if near => self.rail(p),
                Part::Settle if near => self.settle(p),
                Part::Counter if near => self.counter(p),
                Part::Partition if near => self.partition(p),
                Part::Shelves if near => self.shelves(p, grade),
                Part::StreetTree if !self.state.skyline() => self.tree(p, grade),
                Part::Goods if near => self.stockpile(p),
                _ => {}
            }
        });
        // The boards on the ground outlast all that stood on them.
        let [w, d] = [b.width, b.depth].map(|v| 2. * (v - 0.7 * WALL));
        self.block([0., 0., 0.], [w, 0.022, d], of::FLOOR);
        for l in 0..=b.floors {
            if !b.standing(damage, l) {
                self.stumps(b.floor(l));
                self.rubble([0., b.floor(l), 0.], b.width * 1.86, b.key, None);
                b.debris(damage, |course| self.broken_course(course));
                break;
            }
            if near {
                self.floor(l);
            }
            if b.covered(damage, l) {
                let h = b.floor(l + 1);
                // A course that stands out around each deck casts a shadow
                // across the row below.
                let of = match self.style {
                    Style::Timbered => of::OAK,
                    Style::Brick if l > 0 => of::BRICKWORK,
                    _ => of::ASHLAR,
                };
                for side in 0..4 {
                    self.turned(side, |s| s.course(side, h, of));
                }
                if !near {
                    let deck = [2. * b.width, 0.02, 2. * b.depth];
                    // The surrounding cornice covers the cut edges.
                    self.piece([0., h - 0.02, 0.], deck, of::FLOOR, |axis, _| axis == 1);
                }
                if l == b.floors {
                    self.crown();
                }
            }
        }
    }
}

/// A number of its own for each house.
fn own(b: &Building) -> f32 {
    grid::unit(grid::hash32(b.key ^ 77))
}

/// The storeys that are lit in the evening, one bit for each: all of the hall, shops, and most
/// of the flats over them.
fn lit(b: &Building) -> u32 {
    if b.trade == Trade::Hall {
        !0
    } else {
        1 | grid::hash32(b.key ^ 5) | grid::hash32(b.key ^ 6)
    }
}

pub(super) fn build(
    m: &mut Architecture,
    trees: &mut Architecture,
    ctx: &PitRoomContext,
    state: &State,
    cuts: &game_sim::mobpit::earth::Excavation,
    mut finish: impl FnMut(Range<usize>, u8),
) -> Works {
    let first = m.materials.len();
    let mut works = Works {
        paving: street::pave(m, ctx, cuts),
        ..Works::default()
    };
    finish(first..m.materials.len(), STREET);
    let buildings = city::buildings(ctx.seed, (ctx.x, ctx.y));
    let district = District::at(ctx.seed, (ctx.x, ctx.y));
    if !state.skyline() && (ctx.x + ctx.y) % 2 == 0 {
        street::garlands(m, &mut works, &buildings, state);
    }
    if !buildings.is_empty() {
        for at in lights(&state.damage) {
            let lamp = Lamp {
                at,
                out: [0.; 2],
                half: [0.16, 0.09],
                power: 45.,
            };
            works.flame(lamp, 1.9);
        }
    }
    for b in buildings {
        let dye = match b.trade {
            Trade::Hall => [0.42, 0.036, 0.017],
            Trade::Books => COPPER,
            Trade::Inn => DYES[0],
            Trade::Cloth => DYES[(b.key as usize >> 8) % 6],
        };
        let style = Style::of(&b);
        let ([x, z], [w, d]) = (b.center, [b.width, b.depth]);
        let [w, d] = if b.turn % 2 == 1 { [d, w] } else { [w, d] };
        let [w, d] = [w, d].map(|v| v - 0.16);
        works.hall = [x - w, z - d, x + w, z + d, b.roof()];
        let tone = own(&b);
        works.tone = tone;
        works.lit = lit(&b);
        Shop {
            m,
            trees,
            works: &mut works,
            b,
            district,
            state,
            dye,
            style,
            tone,
            coat: district.limewash(b.key),
            paint: district.paint(b.key),
            quoins: matches!(style, Style::Brick | Style::Render) && b.key & 16 != 0,
            shutters: b.key % 3 == 1,
            awning: b.key % 5 < 2,
            stripe: 1 + 2 * (b.key % 2) as u8,
            finish: &mut finish,
        }
        .assemble();
    }
    works
}

/// Give each woven face and each shelf a unit square of its own.
pub(crate) fn charts(m: &Architecture, tags: &[u8], uv: &mut [f32]) {
    let points = m.positions.as_chunks::<3>().0;
    let mut i = 0;
    while i < tags.len() {
        if !(BAYS..STREET).contains(&tags[i]) {
            i += 1;
            continue;
        }
        let [a, _, c, _] = points[i..i + 4] else {
            unreachable!()
        };
        let along = if (a[0] - c[0]).abs() > 0.01 { 0 } else { 2 };
        let own = grid::mix(
            71,
            (a[1] * 5.) as u32,
            ((a[along] + c[along]) * 3.).round() as i32,
            along as i32,
        );
        let u = 2. * (own % 128) as f32;
        // A rug begins at another corner than what hangs.
        let chart = if a[1] == c[1] {
            [u, 0., u + 1., 0., u + 1., 1., u, 1.]
        } else {
            [u, 0., u, 1., u + 1., 1., u + 1., 0.]
        };
        uv[i * 2..i * 2 + 8].copy_from_slice(&chart);
        i += 4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{living::Sites, pit_room, terrain, DEFAULT_SEED};

    fn street(ctx: PitRoomContext, state: State) -> (Architecture, Vec<u8>, Works) {
        let layout = pit_room(&ctx);
        let bed = terrain(&ctx);
        let sites = Sites::new(&ctx, &layout, &bed);
        let mut plan = super::super::settlement_plan(&ctx, &layout, &bed, &sites, false);
        plan.city = state;
        let (mesh, tags, _, works) =
            super::super::finish_parts(&ctx, &layout, &bed, &plan, None, None);
        let mut uv = super::super::facade_uv(&mesh);
        charts(&mesh, &tags, &mut uv);
        assert!(mesh.positions.iter().chain(&uv).all(|x| x.is_finite()));
        assert_eq!(tags.len(), mesh.materials.len());
        assert_eq!(tags.iter().filter(|&&t| t == STREET).count(), 4);
        for (i, &tag) in tags.iter().enumerate() {
            if (BAYS..STREET).contains(&tag) {
                assert_eq!(uv[2 * i].fract(), 0.);
                assert!(matches!(uv[2 * i + 1], 0.0 | 1.0));
            }
        }
        // The facade shader gets the original level from the vertex position.
        let solid = &works.solid;
        let heights = solid.positions.as_chunks::<3>().0.iter().map(|p| p[1]);
        assert!(heights.eq(solid.colors.as_chunks::<4>().0.iter().map(|c| c[1])));
        for skin in [solid, &works.panes] {
            let vertices = skin.positions.len() / 3;
            let all = [&skin.normals, &skin.uv, &skin.uv1, &skin.uv2, &skin.colors];
            let wide = all.map(|v| v.len() as f32 / vertices.max(1) as f32);
            assert!(vertices == 0 || wide == [3., 2., 2., 2., 4.]);
            assert!(all.iter().all(|v| v.iter().all(|x| x.is_finite())));
            for code in skin.uv1.iter().skip(1).step_by(2) {
                use distributed_game_world::masonry::Material::*;
                let [material, paint] = [*code as u32 % 32, *code as u32 / 32 % 256];
                // `village.wgsl` is not in the program of a town (`ruin::looks`).
                let village = [
                    (Oak, 15..16),
                    (Pine, 15..16),
                    (Plasterboard, 4..5),
                    (Glasswool, 20..25),
                ]
                .into_iter()
                .any(|(of, paints)| of as u32 == material && paints.contains(&paint));
                assert!(!village, "material {material} with paint {paint}");
            }
            let at =
                |v: &[f32], i: u32| -> Point { std::array::from_fn(|k| v[3 * i as usize + k]) };
            for ids in skin.indices.as_chunks::<3>().0 {
                let [a, b, c] = ids.map(|i| at(&skin.positions, i));
                let [u, v] = [b, c].map(|p| -> Point { std::array::from_fn(|k| p[k] - a[k]) });
                let n = at(&skin.normals, ids[0]);
                let out: f32 = (0..3)
                    .map(|i| {
                        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                        n[i] * (u[j] * v[k] - u[k] * v[j])
                    })
                    .sum();
                assert!(
                    out > -1e-6,
                    "a face looks away from its normal: {a:?} {n:?}"
                );
            }
        }
        (mesh, tags, works)
    }

    #[test]
    fn street_finish_shader_validates() {
        // Reuse the real procedural material, keeping just the uniform
        // fields that the street and magma noise module refer to.
        let source = concat!(
            r#"
struct Uniforms {custom:array<vec4<f32>,16>};
struct Climate {field:vec4<f32>,sun:vec4<f32>,contacts:array<vec4<f32>,145>};
@group(0) @binding(0) var<uniform> u:Uniforms;
@group(1) @binding(0) var<uniform> climate:Climate;
"#,
            include_str!("../render/magma-state.wgsl"),
            "\n",
            include_str!("../render/city.wgsl"),
            r#"
@fragment fn sample(@location(0) p:vec2<f32>)->@location(0) vec4<f32> {
    let finish=street(p,vec2(.01),vec3(.5),vec2(0.),vec3(.5,.465,.415),climate.field.z);
    return vec4(finish.color,finish.roughness);
}
"#,
        );
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(source)));
    }

    #[test]
    fn the_paving_ends_at_the_disturbed_soil() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let (block, tags, works) = street(ctx, State::default());
        let intact = works.paving.expect("intact street");
        assert_eq!(intact.len(), 6);
        let points = block.positions.as_chunks::<3>().0;
        let colors = block.colors.as_chunks::<3>().0;
        let pigment = colors[block.indices[intact.start] as usize];
        assert!(block.indices[intact].iter().all(|&index| {
            let [x, y, z] = points[index as usize];
            x.abs() == game_sim::arena::HALF
                && z.abs() == game_sim::arena::HALF
                && y == 0.012
                && tags[index as usize] == STREET
        }));
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        assert!(room.excavate([0., 0., 0.]));
        let mut mesh = Architecture::default();
        assert!(street::pave(&mut mesh, &ctx, room.cuts()).is_none());
        // Excavation subdivides the slab without shifting its material chart.
        assert!(mesh.colors.as_chunks::<3>().0.iter().all(|c| *c == pigment));
        let next = PitRoomContext {
            x: ctx.x + 1,
            ..ctx
        };
        let adjacent = game_sim::mobpit::RoomMovement::new(next);
        let mut mesh_next = Architecture::default();
        assert!(street::pave(&mut mesh_next, &next, adjacent.cuts()).is_some());
        let other = mesh_next.colors.as_chunks::<3>().0[0];
        assert_eq!((other[0] - pigment[0]) * 2048., 1.);
        assert_eq!(other[1..], pigment[1..]);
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

    /// The area of the triangles picked by a corner and by their middle, in m2.
    fn area(skin: &crate::architecture::stones::Skin, pick: impl Fn(usize, Point) -> bool) -> f32 {
        let at = |i: u32| -> Point { std::array::from_fn(|k| skin.positions[3 * i as usize + k]) };
        let triangles = skin.indices.as_chunks::<3>().0.iter();
        triangles
            .map(|ids| {
                let [a, b, c] = ids.map(at);
                if !pick(
                    ids[0] as usize,
                    std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.),
                ) {
                    return 0.;
                }
                let [u, v] = [b, c].map(|p| -> Point { std::array::from_fn(|k| p[k] - a[k]) });
                let n: Point = std::array::from_fn(|i| {
                    let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                    u[j] * v[k] - u[k] * v[j]
                });
                0.5 * n.iter().map(|v| v * v).sum::<f32>().sqrt()
            })
            .sum()
    }

    fn triangle_budget(detail: Distance) -> usize {
        match detail {
            Distance::Interior => 140_000,
            Distance::Street => 30_000,
            Distance::Skyline => 8_000,
        }
    }

    #[test]
    fn every_market_block_fits_its_geometry_budget_at_all_distances() {
        for y in -62..=-58 {
            for x in 18..=22 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let mut sizes = [0; 3];
                for (i, detail) in [Distance::Interior, Distance::Street, Distance::Skyline]
                    .into_iter()
                    .enumerate()
                {
                    let mut mesh = Architecture::default();
                    let state = State {
                        detail,
                        ..Default::default()
                    };
                    let works = build(
                        &mut mesh,
                        &mut Architecture::default(),
                        &ctx,
                        &state,
                        &Default::default(),
                        |_, _| {},
                    );
                    sizes[i] = (mesh.indices.len()
                        + works.solid.indices.len()
                        + works.panes.indices.len())
                        / 3;
                    assert!(
                        sizes[i] < triangle_budget(detail),
                        "{ctx:?} {detail:?} {}",
                        sizes[i]
                    );
                }
                assert!(
                    sizes[2] < sizes[1] && sizes[1] < sizes[0],
                    "{ctx:?} {sizes:?}"
                );
            }
        }
    }

    #[test]
    fn a_front_has_no_gap_between_its_wall_and_its_windows() {
        for (x, y) in [(20, -60), (21, -60), (22, -62)] {
            let ctx = PitRoomContext {
                x,
                y,
                seed: DEFAULT_SEED,
            };
            for detail in [Distance::Interior, Distance::Street, Distance::Skyline] {
                let (m, tags, works) = street(
                    ctx,
                    State {
                        detail,
                        ..Default::default()
                    },
                );
                let near = detail == Distance::Interior;
                for b in city::buildings(DEFAULT_SEED, (x, y)) {
                    // The front of the first floor, up to the course over it.
                    let normal = {
                        let ([x, z], [u, v]) = (b.point(0., -1.), b.center);
                        [x - u, 0., z - v]
                    };
                    let [low, high] = [b.floor(1), b.floor(2) - city::JOIST];
                    let skin = &works.solid;
                    let faces = area(skin, |i, [x, h, z]| {
                        let [u, v] = b.local(x, z);
                        let code = skin.uv1[2 * i + 1] as u32 % 32;
                        let way: f32 = (0..3).map(|k| normal[k] * skin.normals[3 * i + k]).sum();
                        way > 0.9
                            && (low..high).contains(&h)
                            && u.abs() < b.width
                            && if code == u32::from(of::WINDOW.0) {
                                detail != Distance::Skyline && (v + b.depth).abs() < 0.2
                            } else {
                                [of::BRICKWORK.0, of::RENDER.0]
                                    .map(u32::from)
                                    .contains(&code)
                                    && (v + b.depth).abs() < 0.001
                            }
                    });
                    let panes = area(&works.panes, |i, [x, h, z]| {
                        let [u, v] = b.local(x, z);
                        let way: f32 = (0..3)
                            .map(|k| normal[k] * works.panes.normals[3 * i + k])
                            .sum();
                        way > 0.9
                            && (low..high).contains(&h)
                            && u.abs() < b.width
                            && (v + b.depth).abs() < 0.2
                    });
                    let whole = 2. * b.width * (high - low);
                    let open = whole - faces - panes;
                    assert!(
                        open.abs() < 0.01 * whole,
                        "{detail:?}: {open} of {whole} m2"
                    );
                }
                let count = |skin: &crate::architecture::stones::Skin| skin.indices.len() / 3;
                let triangles = m.indices.len() / 3 + count(&works.solid) + count(&works.panes);
                eprintln!("room {x}/{y}, {detail:?}: {triangles} triangles");
                assert!(triangles < triangle_budget(detail));
                assert_eq!(tags.contains(&(BAYS + STOCK)), near);
                assert!(!works.lamps.is_empty());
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
            assert_eq!(state.update(distance, false), changed);
            assert_eq!(state.detail, detail);
        }
    }

    #[test]
    fn probe_shelter_ends_at_the_highest_surviving_deck() {
        let lots = city::buildings(DEFAULT_SEED, (20, -60));
        let hall = *lots.iter().find(|b| b.trade == Trade::Hall).unwrap();
        let [x, y] = hall.center;
        let mut damage = Damage::default();
        let under = |damage: &Damage, z| covered_at(&lots, damage, [x, y, z]);
        assert!(under(&damage, hall.roof() - 0.01));
        assert!(!under(&damage, hall.roof()));
        assert!(!under(&damage, hall.roof() + 5.));
        for _ in 0..3 {
            assert!(damage.strike(&lots, [x, y, hall.floor(2) - 0.08], 2));
        }
        assert!(!under(&damage, hall.floor(2) - 0.01));
        assert!(!under(&damage, hall.floor(1) + 0.01));
        assert!(under(&damage, hall.floor(1) - 0.01));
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
        let mut works = Works::default();
        Shop {
            b,
            district: District::Market,
            m: &mut Architecture::default(),
            trees: &mut Architecture::default(),
            works: &mut works,
            state: &state,
            dye: COPPER,
            style: Style::Ashlar,
            tone: 0.,
            coat: 0,
            paint: 11,
            quoins: false,
            shutters: false,
            awning: false,
            stripe: 1,
            finish: &mut |_, _| {},
        }
        .rubble([0., b.floor(2), 0.], b.width * 1.86, b.key, None);
        let heights = works.solid.positions.iter().skip(1).step_by(3).copied();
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
        let [x, y] = hall.point(-2.3, -hall.depth);
        // How much of the wall of this bay is in the way of a player.
        let bay = |works: &Works| {
            area(&works.solid, |i, [u, h, v]| {
                works.solid.uv1[2 * i + 1] as u32 % 32 == u32::from(of::BRICKWORK.0)
                    && (v - y).abs() < 0.3
                    && (u - x).abs() < 0.77
                    && (0.34..2.25).contains(&h)
            })
        };
        let whole = bay(&street(ctx, state.clone()).2);
        assert!(state.damage.strike(&lots, [x, y, 1.3], 1));
        let cracked = street(ctx, state.clone()).2;
        assert!((bay(&cracked) - whole).abs() < 0.01 * whole);
        assert!(state.damage.strike(&lots, [x, y, 1.3], 2));
        let breached = street(ctx, state).2;
        assert_eq!(bay(&breached), 0.);
        // Broken blocks stay at the two jambs and the header. Both faces, the
        // sill, the trim and the panes must leave the way clear.
        let mut exposed = false;
        for skin in [&breached.solid, &breached.panes] {
            for &[u, h, v] in skin.positions.as_chunks::<3>().0 {
                if (v - y).abs() < 0.39 && (0.34..2.25).contains(&h) {
                    assert!((u - x).abs() > 0.77, "blocked by {u} {h} {v}");
                    exposed |= u < x && (u - x).abs() < 1.32;
                }
            }
        }
        assert!(exposed);
    }
}
