//! The pieces of an old wall or a cottage: parts of what stands, and batches of
//! what came loose. Their shapes are `architecture::stones`.
use super::*;
use crate::architecture::stones::{self, around, litter::Litter, Area, Range, Skin, CLEAR};
use distributed_game::collide::Colliders;
use distributed_game_three::{
    three_rs_wasm::{
        deformation, material::MeshStandardMaterial, math::Matrix4, shadow::ShadowProgram,
    },
    wgpu,
};
use distributed_game_world::masonry::{
    camp::{Kind, BAY},
    center,
    daylight::{Dawn, Daylight, ALL},
    moved, wire, Breaks, Building, Cells, Frame, Hall, Loose, Piece, Plan, Seat, V3,
};
use game_sim::mobpit::{
    boundary::{less, part, theirs, Sides},
    camp::{bare, Built, Part},
};
use std::{cell::OnceCell, collections::BTreeSet};

mod quarter;
use quarter::Quarter;

/// How many loose stones are drawn as one.
const BATCH: usize = 32;

/// From how many places of a hall one looks for its light in a frame.
const LOOKS: usize = 50;

/// How far from the walls of a house plants begin (m).
const YARD: f32 = 1.;
/// While as many stones move their dust hides where crumbs will lie.
const FEW: usize = 20;

/// How a room's wall is now, as its authority tells.
#[derive(Clone, Deserialize)]
pub(super) struct News {
    pub rx: i32,
    pub ry: i32,
    damage: Vec<u8>,
    #[serde(default)]
    pub city: Vec<u8>,
    #[serde(default)]
    pub parking: Vec<u8>,
    /// What players built ([`Built::records`]).
    #[serde(default)]
    pub built: Vec<u8>,
    loose: Vec<Told>,
}

#[derive(Clone, Deserialize)]
struct Told {
    id: u32,
    still: bool,
    at: V3,
    turn: [f32; 4],
    pieces: Vec<u8>,
}

impl Told {
    /// Out of the `plan` that the room has, in that of the seats that are drawn.
    fn lies(&self, plan: &Plan, seat: impl Fn(u16) -> Option<u16>) -> Option<Loose> {
        let long = self.turn.iter().map(|v| v * v).sum::<f32>().sqrt();
        (long > 0.5).then_some(Loose {
            at: self.at,
            turn: self.turn.map(|v| v / long),
            pieces: (wire::unpack(plan, &self.pieces)?.into_iter())
                .map(|p| {
                    Some(Piece {
                        seat: seat(p.seat)?,
                        ..p
                    })
                })
                .collect::<Option<_>>()?,
        })
    }
}

impl News {
    /// What a player collides with in this room.
    pub fn report(&self, seed: u32) -> game_sim::mobpit::ruin::PiecesReport {
        let mut loose = Vec::new();
        for told in self.loose.iter().filter(|t| t.still) {
            wire::lay(told.at, told.turn, &told.pieces, &mut loose);
        }
        game_sim::mobpit::ruin::PiecesReport {
            seed,
            x: self.rx,
            y: self.ry,
            damage: self.damage.clone(),
            city: self.city.clone(),
            parking: self.parking.clone(),
            built: self.built.clone(),
            loose,
        }
    }
}

/// What flies out of a blow, for dust.wgsl.
enum Bits {
    Chips,
    Sparks,
    Splinters,
    Shards,
    Tufts,
    Earth,
    Spray,
    FootDust,
}

/// What a blow or a charge hits.
#[derive(Clone, Copy)]
pub(super) enum Hit {
    Piece(Substance),
    /// By its tier.
    Guardian(u8),
    Earth {
        ceiling: Option<f32>,
    },
    /// By a charge: what somebody built.
    Wall,
    Water,
    /// A shoe lifting fine mineral dust from dry ground.
    Footstep,
    /// By a laser.
    Burn,
}

/// Where something broke or fell hard just now, or where a blow lands.
pub(super) struct Blow {
    /// Room-local, z up.
    pub at: V3,
    /// How far its dust goes (m).
    pub size: f32,
    /// Out of what was hit.
    pub normal: V3,
    pub of: Hit,
    /// A blade strikes sparks from stone and iron.
    pub blade: bool,
    /// In how many seconds.
    pub after: f32,
    /// How much came down there (kg).
    pub weight: f32,
}

impl Blow {
    fn new(at: V3, size: f32, of: Substance) -> Self {
        Self {
            at,
            size,
            normal: [0.; 3],
            of: Hit::Piece(of),
            blade: false,
            after: 0.,
            weight: 0.,
        }
    }

    /// How much the ground shakes under somebody somewhere in its room, up to 0.7.
    pub fn felt(&self, there: V3) -> f64 {
        let away = (0..3).map(|k| (self.at[k] - there[k]).powi(2)).sum::<f32>();
        let near = (1. - away.sqrt() / 24.).max(0.);
        f64::from(near * (0.17 * (self.weight / 50.).powf(0.4)).min(0.7))
    }

    /// For how long its dust hangs in the air (s), as in dust.wgsl.
    fn lasts(&self) -> f32 {
        if matches!(self.of, Hit::Footstep) {
            return 0.68 + self.size;
        }
        let limit = match self.of {
            Hit::Earth { .. } | Hit::Wall => 3.65,
            Hit::Water => 2.35,
            _ => 6.,
        };
        (1.9 + 2.4 * self.size).min(limit)
    }

    /// Colour of the dust and how thick it is, and colour of the bits and what
    /// they are, for dust.wgsl.
    fn looks(&self) -> [[f32; 4]; 2] {
        use Substance::*;
        let of = match self.of {
            Hit::Piece(of) => of,
            Hit::Guardian(tier) => {
                let ([r, g, b], [u, v, w]) = match tier {
                    1 => ([0.55, 0.54, 0.45], [0.27, 0.27, 0.22]),
                    2 => ([0.68, 0.66, 0.63], [0.44, 0.43, 0.41]),
                    3 => ([0.40, 0.44, 0.48], [0.13, 0.16, 0.19]),
                    _ => ([0.38, 0.35, 0.33], [0.13, 0.11, 0.10]),
                };
                let bits = if self.blade {
                    Bits::Sparks
                } else {
                    Bits::Chips
                };
                return [[r, g, b, 0.8], [u, v, w, f32::from(bits as u8)]];
            }
            Hit::Earth { .. } => {
                return [
                    [0.53, 0.358, 0.193, 1.],
                    [0.38, 0.226, 0.11, f32::from(Bits::Earth as u8)],
                ];
            }
            Hit::Wall => {
                return [
                    [0.98, 0.90, 0.78, 1.],
                    [0.56, 0.51, 0.43, f32::from(Bits::Earth as u8)],
                ];
            }
            // The shader has its colours.
            Hit::Water => return [[1.; 4], [1., 1., 1., f32::from(Bits::Spray as u8)]],
            Hit::Footstep => {
                return [
                    [0.63, 0.49, 0.31, 1.18],
                    [0., 0., 0., f32::from(Bits::FootDust as u8)],
                ];
            }
            Hit::Burn => {
                return [
                    [0.30, 0.29, 0.28, 0.75],
                    [1., 1., 1., f32::from(Bits::Sparks as u8)],
                ];
            }
        };
        let ([r, g, b], thick, [u, v, w], bits) = match of {
            Sandstone => ([0.76, 0.69, 0.57], 1., [0.55, 0.45, 0.33], Bits::Chips),
            Granite | Worktop => ([0.66, 0.65, 0.64], 0.8, [0.42, 0.41, 0.40], Bits::Chips),
            Limestone => ([0.79, 0.76, 0.69], 1., [0.66, 0.61, 0.51], Bits::Chips),
            Marble => ([0.88, 0.87, 0.85], 0.9, [0.82, 0.81, 0.78], Bits::Chips),
            Concrete | Reinforced => ([0.70, 0.69, 0.67], 1.1, [0.50, 0.49, 0.47], Bits::Chips),
            Slate => ([0.45, 0.47, 0.50], 0.4, [0.20, 0.22, 0.25], Bits::Chips),
            Brick | Tile => ([0.60, 0.47, 0.40], 1., [0.50, 0.24, 0.15], Bits::Chips),
            Oak => (
                [0.60, 0.49, 0.36],
                0.35,
                [0.44, 0.30, 0.17],
                Bits::Splinters,
            ),
            Pine | Plywood => (
                [0.80, 0.68, 0.50],
                0.35,
                [0.78, 0.58, 0.34],
                Bits::Splinters,
            ),
            Plasterboard => ([0.95, 0.94, 0.92], 1.4, [0.90, 0.89, 0.86], Bits::Chips),
            Glasswool => ([0.90, 0.80, 0.52], 0.2, [0.88, 0.72, 0.34], Bits::Tufts),
            Glass => ([1.; 3], 0., [0.72, 0.88, 0.84], Bits::Shards),
            Shingle => ([0.33, 0.32, 0.31], 0.5, [0.13, 0.13, 0.13], Bits::Chips),
            Iron | Steel => ([0.40, 0.30, 0.24], 0.15, [0.20, 0.15, 0.12], Bits::Chips),
            Ceramic => ([0.80, 0.76, 0.70], 0.3, [0.72, 0.68, 0.60], Bits::Shards),
            Tin => ([0.50, 0.50, 0.50], 0., [0.45, 0.45, 0.45], Bits::Chips),
            Paper => ([0.80, 0.76, 0.66], 0.15, [0.76, 0.71, 0.60], Bits::Tufts),
            Food => ([0.80, 0.70, 0.50], 0.1, [0.70, 0.56, 0.34], Bits::Chips),
            Leaf => ([0.30, 0.36, 0.20], 0., [0.16, 0.28, 0.08], Bits::Tufts),
        };
        let sparks =
            self.blade && matches!(bits, Bits::Chips) && !matches!(of, Plasterboard | Shingle);
        let bits = if sparks { Bits::Sparks } else { bits };
        [[r, g, b, thick], [u, v, w, f32::from(bits as u8)]]
    }
}

/// How solid pieces look, how glass does, and powder on the ground.
pub(super) type Looks = [Arc<Material>; 3];
pub(super) const SOLID: usize = 0;
pub(super) const PANES: usize = 1;
pub(super) const POWDER: usize = 2;

/// The same where the view does not open it: `ALPHA_MASK` in its shader is off.
pub(super) fn solid(look: &Material) -> Material {
    let mut look = look.clone();
    if let Material::Standard(look) = &mut look {
        look.properties.alpha_test = 0.;
    }
    look
}

/// A single sound member can span several boxes (for instance the treads).
/// Dust comes from the changed members, never from the initial snapshot.
pub(super) fn city_blows(
    ctx: &PitRoomContext,
    before: &city::Damage,
    after: &city::Damage,
) -> Vec<Blow> {
    let mut blows = Vec::new();
    let mut seen = HashSet::new();
    for b in city::buildings(ctx.seed, (ctx.x, ctx.y)) {
        b.parts(|part, p| {
            let grade = after.grade(p.member);
            if grade <= before.grade(p.member) || !seen.insert(p.member) {
                return;
            }
            let [x, y] = b.point((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5);
            let stone = matches!(part, city::Part::Wall { .. });
            let normal = if stone {
                let dx = x - b.center[0];
                let dy = y - b.center[1];
                let d = dx.hypot(dy).max(0.1);
                [dx / d, dy / d, 0.1]
            } else {
                [0., 0., 1.]
            };
            blows.push(Blow {
                at: [x, y, (p.base + 1.25).min(p.top)],
                normal,
                size: if grade < 3 {
                    0.37
                } else if stone {
                    1.9
                } else {
                    1.1
                },
                of: Hit::Piece(if stone {
                    Substance::Limestone
                } else {
                    Substance::Oak
                }),
                blade: false,
                after: if b.standing(after, city::level(p.member)) {
                    0.
                } else {
                    p.base * 0.024
                },
                weight: 0.,
            });
        });
        b.debris(before, |p| {
            if after.grade(p.member) <= before.grade(p.member) || !seen.insert(p.member) {
                return;
            }
            let [x, y] = b.point((p.x0 + p.x1) * 0.5, (p.y0 + p.y1) * 0.5);
            blows.push(Blow {
                at: [x, y, p.top],
                normal: [0., 0., 1.],
                size: 0.78,
                of: Hit::Piece(Substance::Limestone),
                blade: false,
                after: 0.,
                weight: 0.,
            });
        });
    }
    blows
}

struct Stone {
    told: Vec<u8>,
    skins: [Skin; 2],
    /// Its centre of mass, as it was built.
    center: V3,
    lies: Loose,
    /// How it moved from the last look to this one (m), to tell when it hits.
    step: V3,
    still: bool,
    /// Whether it never left the halls it was built in.
    housed: bool,
    /// Its place among the batches.
    slot: usize,
}

/// One mesh of many loose stones. Each keeps the shape it was built in and has a
/// joint that carries it, so what moves is a matrix.
struct Batch {
    joints: Vec<Object3D>,
    nodes: [Option<Object3D>; 2],
    /// Which stones, by joint.
    stones: [Option<u32>; BATCH],
    stale: bool,
}

impl Batch {
    fn new(gpu: &mut GpuApp, parent: Object3D) -> Result<Self, String> {
        let mut joints = Vec::new();
        for _ in 0..BATCH {
            let joint = gpu.insert_group();
            let scene = gpu.scene_mut();
            scene.add(parent, joint).map_err(|e| e.to_string())?;
            joints.push(joint);
        }
        Ok(Self {
            joints,
            nodes: [None; 2],
            stones: [None; BATCH],
            stale: false,
        })
    }

    fn draw(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        looks: &Looks,
        loose: &BTreeMap<u32, Stone>,
    ) -> Result<(), String> {
        for (clear, node) in self.nodes.iter_mut().enumerate() {
            if let Some(old) = node.take() {
                gpu.dispose(old).map_err(|e| e.to_string())?;
            }
            let mut skin = Skin::default();
            let mut joint = Vec::new();
            for (i, id) in self.stones.iter().enumerate() {
                let Some(stone) = id.and_then(|id| loose.get(&id)) else {
                    continue;
                };
                skin.join(&stone.skins[clear]);
                joint.resize(skin.positions.len() / 3, [i as f32, 0., 0., 0.]);
            }
            let weight = vec![[1., 0., 0., 0.]; joint.len()];
            let extra = [("skinIndex", joint), ("skinWeight", weight)];
            *node = put(gpu, parent, looks, clear, skin, &extra)?;
            if let Some(node) = *node {
                // One changing joint palette drives the whole loose batch.
                gpu.track_motion(node);
                let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
                item.skin = Some(deformation::Skin {
                    joints: self.joints.clone(),
                    inverse_bind_matrices: vec![Matrix4::IDENTITY; BATCH],
                });
                // Its bounds are those of the wall that the stones were in.
                item.frustum_culled = false;
            }
        }
        self.stale = false;
        Ok(())
    }
}

/// The light in a hall.
struct Light {
    now: Option<Daylight>,
    /// Packed wall openness and floor contacts for the currently drawn pieces.
    grounded_walls: Option<Vec<[f32; 4]>>,
    /// What that was worked out with, for the patches of sun.
    dawn: Option<Dawn>,
    /// Where the sun was, and what its patches throw on.
    sunshine: Option<(V3, Vec<[f32; 4]>)>,
    /// What is worked out to take its place.
    next: Option<Dawn>,
    /// Whether something broke since that was begun.
    stale: bool,
}

impl Light {
    fn geometry_changed(&mut self) {
        self.grounded_walls = None;
        self.stale = true;
        // A bake begun before the latest damage or lot change must never
        // publish a wall field from geometry that is no longer present.
        self.next = None;
    }
}

/// Crumbs, shards and powder.
#[derive(Default)]
struct Lies {
    nodes: [Option<Object3D>; 3],
    stale: bool,
}

pub(super) struct Ruin {
    pub plan: Plan,
    /// The seats of its halves of the walls around it, by side.
    walls: Sides,
    /// The same pieces, and after them the next rooms' halves, with the seats of those.
    both: (Plan, Sides),
    /// What players built, in the seats at the end of its own plan and of that.
    built: [Built; 2],
    /// How often anything of it changed.
    pub changes: u32,

    /// What it knows to be left of those. They stand in the plans of the next rooms, which
    /// tell of themselves only to who is close to them.
    pub beyond: [Vec<Piece>; 4],
    /// For each seat those that touch it.
    beside: Vec<Vec<u16>>,
    /// For each hall how much is left of what keeps it dry.
    dry: Vec<f32>,
    light: Vec<Light>,
    pub damage: Vec<u8>,
    standing: Vec<Piece>,
    /// What feet stand on of that, once somebody is near.
    treads: OnceCell<Colliders>,
    /// Where a house is tried out, and nothing else shows.
    lot: Option<Area>,
    quarters: Vec<Quarter>,
    litter: Lies,
    overgrowth: overgrowth::Overgrowth,
    /// Where nothing grows because of it.
    ground: Vec<Area>,
    /// The same of what fell and lies still, and how often that changed. Nothing
    /// grows there.
    pub rubble: Vec<Area>,
    /// Nothing grows below these.
    pub floors: Vec<Area>,
    pub heaps: u32,
    loose: BTreeMap<u32, Stone>,
    batches: Vec<Batch>,
    /// What burns, and whether that may have changed.
    pub hearths: fire::Hearths,
    lit: bool,
    /// Whether any news came yet. What broke before that raises no dust.
    told: bool,
}

/// Four numbers for each corner, by name.
type Extra<'a> = (&'a str, Vec<[f32; 4]>);

pub(super) fn mesh(skin: Skin, extra: &[Extra]) -> Result<Arc<BufferGeometry>, String> {
    piece_mesh(skin, extra, false)
}

// The shadow pass requests geometry without vertex colors. Use the otherwise
// unused tangent on static city walls so both passes share one packed buffer
// and index buffer. Keep the tone (noise seed) in the untransformed component.
pub(super) fn facade_mesh(mut skin: Skin) -> Result<Arc<BufferGeometry>, String> {
    for color in skin.colors.as_chunks_mut::<4>().0 {
        let [tone, _, up, fresh] = *color;
        *color = [up, fresh, 1., tone];
    }
    piece_mesh(skin, &[], true)
}

fn piece_mesh(skin: Skin, extra: &[Extra], facade: bool) -> Result<Arc<BufferGeometry>, String> {
    let mut mesh = attribute_mesh(skin.positions, skin.uv, skin.indices)?;
    if facade {
        distributed_game_three::gpu::set_shadow_payload(&mut mesh, skin.colors)
            .map_err(|e| e.to_string())?;
    } else {
        let colors = BufferAttribute::new(skin.colors, 4, false).map_err(|e| e.to_string())?;
        mesh.set_attribute("color", Attribute::F32(colors));
    }
    let extra = extra
        .iter()
        .map(|(name, data)| (*name, data.as_flattened().to_vec(), 4));
    for (name, data, width) in [
        ("normal", skin.normals, 3),
        ("uv1", skin.uv1, 2),
        ("uv2", skin.uv2, 2),
    ]
    .into_iter()
    .chain(extra)
    {
        let data = BufferAttribute::new(data, width, false).map_err(|e| e.to_string())?;
        mesh.set_attribute(name, Attribute::F32(data));
    }
    Ok(Arc::new(mesh))
}

/// Only the solid parts of static city fronts use the tangent layout.
/// Grid Phong materials also disable vertex colors, even on moving stones
/// that need their joint indices and weights.
pub(super) fn put_front(
    gpu: &mut GpuApp,
    parent: Object3D,
    fronts: &Looks,
    look: usize,
    skin: Skin,
) -> Result<Option<Object3D>, String> {
    if look != SOLID {
        return put(gpu, parent, fronts, look, skin, &[]);
    }
    if skin.indices.is_empty() {
        return Ok(None);
    }
    mount(gpu, parent, fronts, SOLID, facade_mesh(skin)?).map(Some)
}

fn put(
    gpu: &mut GpuApp,
    parent: Object3D,
    looks: &Looks,
    look: usize,
    skin: Skin,
    extra: &[Extra],
) -> Result<Option<Object3D>, String> {
    if skin.indices.is_empty() {
        return Ok(None);
    }
    mount(gpu, parent, looks, look, mesh(skin, extra)?).map(Some)
}

fn mount(
    gpu: &mut GpuApp,
    parent: Object3D,
    looks: &Looks,
    look: usize,
    geometry: Arc<BufferGeometry>,
) -> Result<Object3D, String> {
    let node = gpu
        .spawn_with_material(
            parent,
            geometry,
            Arc::clone(&looks[look]),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.name = ["Stones", "Panes", "Powder"][look].into();
    item.cast_shadow = look == SOLID;
    item.receive_shadow = true;
    // Powder lies below all else that one sees through. Panes come after water
    // and fire, before rain and dust.
    item.render_order = [0, 7, -1][look];
    Ok(node)
}

impl Ruin {
    pub fn has_seat(&self, seat: usize) -> bool {
        self.standing
            .iter()
            .any(|piece| usize::from(piece.seat) == seat)
    }

    pub fn new(
        (plan, walls): (Plan, Sides),
        both: (Plan, Sides),
        overgrowth: overgrowth::Overgrowth,
    ) -> Self {
        let standing = wire::unpack_damage(&plan, &[]);
        let whole = wire::unpack_damage(&both.0, &[]);
        let beyond = both.1.each_ref().map(|seats| part(&whole, seats));
        let still = Frame::level([0.; 3]);
        let mut ground = Vec::new();
        for &on in &plan.ground {
            let lowest = |p: &&Piece| {
                let seat = p.seat(&plan);
                seat.frame == on && plan.is_lowest(seat)
            };
            let stones = standing.iter().filter(lowest);
            let stones = stones.flat_map(|p| p.boxes(&plan, &still));
            // Nor does anything grow where people live: between the outermost
            // ends of their rooms. They keep the way around them free.
            let halls = plan.halls.iter().filter(|hall| hall.frame == on);
            let ends = halls.flat_map(|hall| plan.ends(hall));
            let lived = ends.map(|ends| ends.map(|[x, y, _]| [x, y])).reduce(around);
            let yard = if lived.is_some() { YARD } else { 0. };
            let all = stones.map(|b| b.map(|[x, y, _]| [x, y])).chain(lived);
            ground.extend(all.map(|[lo, hi]| [lo.map(|v| v - yard), hi.map(|v| v + yard)]));
        }
        Self {
            ground,
            quarters: Quarter::all(&plan),
            standing,
            treads: OnceCell::new(),
            lot: None,
            beside: plan.neighbours(),
            walls,
            both,
            built: Default::default(),
            changes: 0,

            beyond,
            dry: vec![1.; plan.halls.len()],
            light: plan
                .halls
                .iter()
                .map(|_| Light {
                    now: None,
                    grounded_walls: None,
                    dawn: None,
                    sunshine: None,
                    next: None,
                    stale: true,
                })
                .collect(),
            plan,
            overgrowth,
            litter: Lies::default(),
            damage: Vec::new(),
            rubble: Vec::new(),
            floors: Vec::new(),
            heaps: 0,
            loose: BTreeMap::new(),
            batches: Vec::new(),
            hearths: fire::Hearths::default(),
            lit: false,
            told: false,
        }
    }

    /// How much of what was built in an area still stands, from 0 to 1.
    pub fn left(&self, area: Area) -> f32 {
        let there = |seat: &Seat| crate::grounding::seat_in_area(&self.plan, seat, &area);
        let first = self.built[0].first().unwrap_or(self.plan.seats.len());
        let seats = self.plan.seats[..first].iter().filter(|seat| there(seat));
        let built: usize = seats.map(|seat| seat.cells.count()).sum();
        let standing = self.standing.iter().filter(|p| usize::from(p.seat) < first);
        let standing = standing.filter(|p| there(p.seat(&self.plan)));
        let standing: usize = standing.map(|piece| piece.cells.count()).sum();
        standing as f32 / built.max(1) as f32
    }

    /// Show nothing in this area, or everything again.
    pub fn give_way(&mut self, lot: Option<Area>) {
        if self.lot != lot {
            self.lot = lot;
            self.quarters.iter_mut().for_each(|q| q.spoil(|_| true));
            self.light.iter_mut().for_each(Light::geometry_changed);
        }
    }

    /// Whether all that stands was drawn at least once.
    pub fn built(&self) -> bool {
        self.quarters.iter().all(Quarter::built)
    }

    // Moving stones have joints and can leave the bounds of their original
    // wall. Only standing sections have stable room-space strip bounds.
    // Light goes through glass, so that it is not among them.
    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        self.quarters.iter().flat_map(Quarter::surfaces)
    }

    /// What grows on them.
    pub fn plants(&self) -> impl Iterator<Item = &clip::Surface> {
        self.overgrowth.surfaces()
    }

    /// Draw some of what stands anew where it changed, or where the `eye`, in the
    /// frame of `parent`, came close or went away, and then what lies on the `ground`
    /// and some of the new light.
    /// A whole wall is more than a frame has time for, and until then a stone that came
    /// out of it is drawn twice in one place.
    pub fn mend(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        (looks, meshes): (&Looks, &mut MeshCache),
        plants: Option<(&Vegetation, Season)>,
        eye: Vector3,
        ground: impl Fn(f32, f32) -> f32,
    ) -> Result<(), String> {
        if let Some((plants, season)) = plants {
            let standing = &self.standing;
            self.overgrowth
                .mend(gpu, parent, plants, season, standing, eye)?;
        }
        let plan = &self.plan;
        let standing = crate::grounding::visible_pieces(plan, &self.standing, self.lot.as_ref());
        let standing = standing.as_ref();
        let add = |skin: &mut Skin, place, range| {
            skin.add_part(plan, &self.beside, standing, place, range);
        };
        let mut busy = false;
        for quarter in &mut self.quarters {
            quarter.look(eye);
            busy = busy || quarter.mend(gpu, parent, (looks, meshes), plan, add)?;
        }
        if busy {
            return Ok(());
        }
        let moving = self.loose.values().filter(|s| !s.still).count();
        if self.litter.stale && moving < FEW {
            for old in self.litter.nodes.iter_mut().filter_map(Option::take) {
                gpu.dispose(old).map_err(|e| e.to_string())?;
            }
            let lying = self.loose.iter().filter(|(_, stone)| stone.still);
            let lying = lying.map(|(&id, stone)| (id, &stone.lies));
            let Litter {
                solid,
                clear,
                powder,
                buried,
            } = Litter::of(
                &self.plan,
                &self.standing,
                |seat| self.built[0].is_taken(seat),
                lying,
                ground,
            );
            for (look, skin) in [solid, clear, powder].into_iter().enumerate() {
                self.litter.nodes[look] = put(gpu, parent, looks, look, skin, &[])?;
            }
            self.litter.stale = false;
            // Plants take long to grow anew: once, when everything came to rest.
            if moving == 0 {
                let boxes = self.loose.values().flat_map(|s| s.lies.boxes(&self.plan));
                let mut rubble: Vec<_> = boxes.map(|b| b.map(|[x, y, _]| [x, y])).collect();
                rubble.extend(buried);
                let floors: Vec<_> = self.decks().collect();
                if self.rubble != rubble || self.floors != floors {
                    (self.rubble, self.floors) = (rubble, floors);
                    self.heaps += 1;
                }
            }
        } else if let Some(i) = self.light.iter().position(|l| l.stale || l.next.is_some()) {
            let light = &mut self.light[i];
            if let Some(next) = &mut light.next {
                if let Some(now) = next.advance(LOOKS) {
                    light.now = Some(now);
                    light.grounded_walls = None;
                    light.dawn = light.next.take();
                    light.sunshine = None;
                }
            } else {
                let next = Dawn::new(&self.plan, standing, &self.plan.halls[i]);
                let stays = light.now.as_ref().is_some_and(|l| l.stays(&next));
                light.next = (!stays).then_some(next);
                light.stale = false;
            }
        }
        Ok(())
    }

    /// Draw the flames anew if some of what burns is gone.
    pub fn kindle(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
        flames: &Arc<Material>,
    ) -> Result<(), String> {
        if std::mem::replace(&mut self.lit, true) {
            return Ok(());
        }
        let seats = self.standing.iter().map(|p| p.seat(&self.plan));
        let fires = self.plan.fires(seats).into_iter();
        let coals: Vec<_> = (self.plan.seats.iter())
            .filter(|seat| seat.is_warm() && !seat.burns())
            .map(|seat| self.plan.box_of(seat).map(|[x, y, _]| [x, y]))
            .collect();
        let bowls = fires.map(|([x, y, z], radius)| fire::FireBowl {
            origin: [x, z, y],
            radius,
            rim: coals.iter().any(|area| holds(area, [x, y], 0.)),
        });
        let bowls: Vec<_> = bowls.collect();
        if self.hearths.bowls != bowls {
            if let Some(old) = self.hearths.flames.take() {
                gpu.dispose(old).map_err(|e| e.to_string())?;
            }
            self.hearths = fire::Hearths::kindled(gpu, parent, ctx, bowls, flames)?;
        }
        Ok(())
    }

    /// The highest stone under a place that lies no higher than `limit`.
    pub fn tread(&self, at: [f32; 2], limit: f32) -> Option<f32> {
        let treads = self.treads.get_or_init(|| {
            let mut treads = Colliders::new();
            for (solid, base) in game_sim::mobpit::ruin::solids(&self.plan, &self.standing, &[]) {
                treads.push_with_base(solid, base);
            }
            treads
        });
        Some(treads.ground_below(at, limit, u32::MAX)?.height)
    }

    /// Whether a place in the room is in one of the halls.
    pub fn shelters(&self, at: V3) -> bool {
        self.plan.shelters(at)
    }

    /// What is at a point of the room.
    pub fn substance(&self, at: V3) -> Option<Substance> {
        let there = |piece: &&Piece, at: V3| {
            let at = self.plan.frame(piece).find(at);
            let [lo, hi] = piece.bounds(&self.plan);
            (0..3).all(|k| (lo[k] - 0.03..hi[k] + 0.03).contains(&at[k]))
        };
        let lies = |stone: &Stone| {
            let lies = &stone.lies;
            let built = moved(&self.plan, &lies.pieces, lies.at, lies.turn).find(at);
            lies.pieces.iter().find(|p| there(p, built)).copied()
        };
        let stands = self.standing.iter().find(|p| there(p, at)).copied();
        let piece = stands.or_else(|| self.loose.values().find_map(lies))?;
        Some(piece.seat(&self.plan).material)
    }

    /// Corners of all faces of what stands and does not burn, across from the first
    /// one last. Like those of its mesh they are along x, up and along y.
    pub fn faces(&self) -> impl Iterator<Item = [V3; 4]> + '_ {
        let cold = self
            .standing
            .iter()
            .filter(|p| !p.seat(&self.plan).is_warm());
        let sides = cold.flat_map(|p| p.sides(&self.plan));
        sides.map(|side| side.map(|[x, y, z]| [x, z, y]))
    }

    /// The hall closest to the middle of a room that lies so far away, and its
    /// walls for climate.wgsl, with those of a room in front of it.
    pub fn hall(&self, away: [f32; 2]) -> Option<(usize, [[f32; 4]; 4])> {
        let halls = self.plan.halls.iter().zip(&self.dry).enumerate();
        let halls = halls.map(|(i, (hall, dry))| {
            let walls = |[from, to]: [V3; 2]| {
                let [w, e] = [from[0], to[0]].map(|x| x + away[0]);
                let [n, s] = [to[1], from[1]].map(|y| away[1] - y);
                [w, n, e, s]
            };
            let mut ends = self.plan.ends(hall);
            let main = ends.next().expect("its own");
            let [[_, _, low], [_, _, high]] = main;
            let (main, ahead) = (walls(main), ends.next().map(walls));
            let [w, n, e, s] = main;
            let far = w.max(-e).max(0.).hypot(n.max(-s).max(0.));
            let roof = [high, *dry, low, hall.pitch];
            let [end, begin] = self.plan.between(hall).unwrap_or_default();
            let between = [end, begin, 0., 0.];
            (far, (i, [main, roof, between, ahead.unwrap_or(main)]))
        });
        halls.min_by(|a, b| a.0.total_cmp(&b.0)).map(|h| h.1)
    }

    /// The light in a hall. That of the day is a part of what there is on the
    /// whole, but a cellar stays darker than a room. Then comes what falls out of it,
    /// how open its walls are, where others stand within it, and what the patches throw on
    /// that the sun makes, which is in that direction.
    pub fn daylight(
        &mut self,
        hall: usize,
        sun: V3,
        fire: bool,
    ) -> impl Iterator<Item = [f32; 4]> + '_ {
        let light = &mut self.light[hall];
        let standing = (light.now.is_none() || light.grounded_walls.is_none()).then(|| {
            crate::grounding::visible_pieces(&self.plan, &self.standing, self.lot.as_ref())
        });
        if light.now.is_none() {
            // Someone is in there already.
            let mut dawn = Dawn::new(
                &self.plan,
                standing.as_deref().unwrap(),
                &self.plan.halls[hall],
            );
            light.now = dawn.advance(ALL);
            light.dawn = Some(dawn);
        }
        // Apply the setting to each completed field, including a replacement
        // baked after damage. A demolished hearth cannot relight while it bakes.
        if let (Some(dawn), Some(now)) = (&light.dawn, &mut light.now) {
            dawn.set_hearths(now, fire && !self.hearths.bowls.is_empty());
        }
        // The patches creep by two degrees at a time, except at the horizon
        // where a ray that previously missed the floor now reaches it.
        let near = |was: &V3| {
            (was[2] > 0.) == (sun[2] > 0.) && (0..3).map(|k| was[k] * sun[k]).sum::<f32>() > 0.9994
        };
        if !light.sunshine.as_ref().is_some_and(|(was, _)| near(was)) {
            light.sunshine = light.dawn.as_ref().map(|d| (sun, d.sunshine(sun)));
        }
        let all = light.now.as_ref();
        if let Some(field) = all.filter(|_| light.grounded_walls.is_none()) {
            let mut packed = field.walls.as_chunks::<4>().0.to_vec();
            crate::grounding::Floor::pack_cottage(
                &self.plan,
                standing.as_deref().unwrap(),
                &self.plan.halls[hall],
                &mut packed,
            );
            light.grounded_walls = Some(packed);
        }
        let (day, evening) = all.map_or((&[][..], &[][..]), |l| l.light.split_at(ALL));
        let glow = all.map_or(&[][..], |l| l.glow.as_chunks().0);
        let walls = light.grounded_walls.as_deref().unwrap_or_default();
        let apart = all.map_or(&[][..], |l| l.apart.as_chunks().0);
        let mean = day.iter().map(|l| l[0]).sum::<f32>() / ALL as f32;
        let part = move |l: &[f32; 4]| l.map(|v| v / mean.max(0.008));
        let sunshine = light.sunshine.iter().flat_map(|s| &s.1).map(part);
        let day = day.iter().map(part);
        day.chain(
            evening
                .iter()
                .chain(glow)
                .chain(walls)
                .chain(apart)
                .copied(),
        )
        .chain(sunshine)
    }

    /// Where the hedges of a building like this one stand in the room.
    pub fn hedges(&self, what: Building) -> impl Iterator<Item = [[f32; 2]; 2]> + '_ {
        let place = |[x, y]: [f32; 2]| {
            let [x, y, _] = self.plan.frames[0].place([x, y, 0.]);
            [x, y]
        };
        what.hedges().into_iter().map(move |line| line.map(place))
    }

    /// Whether something this wide would grow into the wall as it was built.
    pub fn covers(&self, at: [f32; 2], radius: f32) -> bool {
        self.ground.iter().any(|b| holds(b, at, radius))
    }

    /// Whether a fallen stone lies where something grows, or a floor is over it or so
    /// close that it would grow through.
    pub fn buries(&self, at: [f32; 2], radius: f32) -> bool {
        self.rubble.iter().any(|b| holds(b, at, 0.1))
            || self.floors.iter().any(|b| holds(b, at, radius))
    }

    /// Where another loose stone goes: with others that are new as well, or
    /// where few have to be drawn anew with it.
    fn free_slot(&self) -> usize {
        let filled = |b: &Batch| b.stones.iter().flatten().count();
        let batches = self.batches.iter().enumerate();
        let least = batches
            .filter(|(_, b)| filled(b) < if b.stale { BATCH } else { BATCH / 2 })
            .min_by_key(|(_, b)| (!b.stale, filled(b)));
        let free = least.map(|(i, b)| {
            let free = b.stones.iter().position(Option::is_none);
            i * BATCH + free.expect("one is free")
        });
        free.unwrap_or(self.batches.len() * BATCH)
    }

    /// Take in what is left of all that stands. Returns where something broke.
    fn stand(&mut self, standing: Vec<Piece>) -> Vec<Blow> {
        let plan = &self.plan;
        let mut blows = Vec::new();
        let now: BTreeSet<Piece> = standing.iter().copied().collect();
        let before: BTreeSet<Piece> = self.standing.iter().copied().collect();
        self.standing = standing;
        self.treads.take();
        // Chipped where it stands, or out of its seat.
        let mut lost: BTreeMap<u16, Cells> = BTreeMap::new();
        for piece in before.difference(&now) {
            let lost = lost.entry(piece.seat).or_default();
            piece.cells.iter().for_each(|i| lost.put(i));
        }
        for piece in now.difference(&before) {
            let lost = lost.entry(piece.seat).or_default();
            piece.cells.iter().for_each(|i| lost.take(i));
        }
        let broke = |(seat, c): &(&u16, &Cells)| c.count() > 0 && !self.built[0].is_taken(**seat);
        for (&seat, &cells) in lost.iter().filter(broke) {
            let of = plan.seats[usize::from(seat)].material;
            // A pane goes to bits everywhere at once.
            let spots = if of.traits().breaks == Breaks::Shatters {
                4
            } else {
                1
            };
            let all: Vec<_> = cells.iter().collect();
            for some in all.chunks(all.len().div_ceil(spots)) {
                let mut cells = Cells::default();
                some.iter().for_each(|&i| cells.put(i));
                let size = 0.22 + 0.05 * (some.len() as f32).sqrt();
                blows.push(Blow::new(Piece { seat, cells }.center(plan), size, of));
            }
        }
        let mut changed: BTreeSet<usize> = lost.keys().map(|&s| usize::from(s)).collect();
        // What was behind them shows now.
        let behind = lost.keys().flat_map(|&s| &self.beside[usize::from(s)]);
        changed.extend(behind.map(|&s| usize::from(s)));
        self.overgrowth.shake(&changed);
        self.dry = dry(plan, &self.standing);
        self.litter.stale = true;
        if before != now {
            self.light.iter_mut().for_each(Light::geometry_changed);
        }
        self.lit = false;
        for quarter in &mut self.quarters {
            quarter.spoil(|place| {
                let shows = |&seat: &usize| stones::shows_in(plan, &plan.seats[seat], place);
                changed.iter().any(shows)
            });
        }
        blows
    }

    /// One in a room without any building, for what players build there.
    pub fn bare() -> Self {
        let none = || (bare(), Sides::default());
        Self::new(none(), none(), overgrowth::Overgrowth::default())
    }

    /// The seat of its own plan that one of the room's is. The next rooms' are in between.
    fn seat(others: &Sides, seat: u16) -> Option<u16> {
        let theirs = theirs(others);
        if theirs.contains(&seat) {
            return None;
        }
        Some(if seat < theirs.start {
            seat
        } else {
            seat - theirs.len() as u16
        })
    }

    /// Take in what players built, and the damage that the room tells of.
    fn learn(&mut self, news: &News) -> Vec<Blow> {
        self.damage = news.damage.clone();
        self.changes += 1;
        let (both, others) = &mut self.both;
        let [own, all] = &mut self.built;
        all.learn(both, &news.built);
        let grown = own.learn(&mut self.plan, &news.built);
        let standing = wire::unpack_damage(both, &news.damage);
        self.beyond = others.each_ref().map(|seats| part(&standing, seats));
        let own = |p: Piece| {
            let seat = Self::seat(&self.both.1, p.seat)?;
            Some(Piece { seat, ..p })
        };
        let standing = standing.into_iter().filter_map(own).collect();
        if let Some(first) = grown {
            self.grow(first);
        }
        self.stand(standing)
    }

    /// There are other seats from the `first` one of these on.
    fn grow(&mut self, first: usize) {
        if first < self.beside.len() {
            // The list of what was built is another one.
            self.beside.truncate(first);
            let known = |&seat: &u16| usize::from(seat) < first;
            self.beside.iter_mut().for_each(|all| all.retain(known));
            self.standing.retain(|p| known(&p.seat));
            self.quarters.iter_mut().for_each(|q| q.spoil(|_| true));
            self.loose.values_mut().for_each(|s| s.told.clear());
        }
        self.plan.join_neighbours(&mut self.beside);
        Quarter::grow(&mut self.quarters, &self.plan, first);
        // Nothing grows through a floor.
        self.litter.stale = true;
    }

    /// What tells what stands: its damage, and all that players built.
    pub fn past(&self) -> [&[u8]; 2] {
        [&self.damage, self.built[0].records()]
    }

    /// Its own plan, what of that players built, and what stands.
    pub fn camps(&self) -> (&Plan, &Built, &[Piece]) {
        (&self.plan, &self.built[0], &self.standing)
    }

    /// The lowest floors that players built.
    pub fn decks(&self) -> impl Iterator<Item = Area> + '_ {
        let [own, _] = &self.built;
        let low = |p: &&Part| !p.gone && p.unit.kind == Kind::Foundation;
        own.parts().iter().filter(low).filter_map(move |p| {
            let on = &self.plan.frames[usize::from(own.frame(p.camp)?)];
            let [x, y, _] = on.place(p.unit.corner());
            let wide = 1e-3 * f32::from(BAY);
            Some([[x, y], [x + wide, y + wide]])
        })
    }

    /// The next room on a side tells what is left of the wall here.
    pub fn hear(&mut self, side: usize, left: &[Piece]) {
        if let Some(standing) = less(&self.standing, &self.walls[side], left) {
            self.stand(standing);
        }
    }

    pub fn show(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        looks: &Looks,
        news: &News,
    ) -> Result<Vec<Blow>, String> {
        let moved = self.loose.values().any(|s| !s.still);
        let same = self.damage == news.damage && self.built[0].records() == news.built;
        let mut blows = if same { Vec::new() } else { self.learn(news) };
        let (plan, (all, others)) = (&self.plan, &self.both);
        let gone: Vec<u32> = self
            .loose
            .keys()
            .copied()
            .filter(|id| !news.loose.iter().any(|t| t.id == *id))
            .collect();
        for id in gone {
            if let Some(stone) = self.loose.remove(&id) {
                // It broke, or was too small to matter any longer.
                let of = stone.lies.pieces[0].seat(plan).material;
                blows.push(Blow::new(stone.lies.at, 0.25, of));
                // Its joint makes it vanish: to draw the batch anew takes long.
                let batch = &mut self.batches[stone.slot / BATCH];
                batch.stones[stone.slot % BATCH] = None;
                let joint = batch.joints[stone.slot % BATCH];
                let item = gpu.scene_mut().get_mut(joint).map_err(|e| e.to_string())?;
                item.scale = Vector3::new(0., 0., 0.);
            }
        }
        for told in &news.loose {
            let Some(lies) = told.lies(all, |seat| Self::seat(others, seat)) else {
                continue;
            };
            let before = self.loose.get(&told.id);
            if before.is_none_or(|s| s.told != told.pieces) {
                let slot = match before {
                    Some(stone) => stone.slot,
                    None => self.free_slot(),
                };
                if slot == self.batches.len() * BATCH {
                    self.batches.push(Batch::new(gpu, parent)?);
                }
                let batch = &mut self.batches[slot / BATCH];
                batch.stones[slot % BATCH] = Some(told.id);
                batch.stale = true;
                let glass = |p: &Piece| p.seat(plan).is_clear();
                let (panes, solid): (Vec<_>, Vec<_>) = lies.pieces.iter().partition(|p| glass(p));
                let stone = Stone {
                    told: told.pieces.clone(),
                    skins: [solid, panes].map(|pieces| Skin::cluster(plan, &pieces)),
                    center: center(plan, &lies.pieces),
                    lies: lies.clone(),
                    step: [0.; 3],
                    still: false,
                    housed: true,
                    slot,
                };
                self.loose.insert(told.id, stone);
            }
            let Some(stone) = self.loose.get_mut(&told.id) else {
                continue;
            };
            stone.still = told.still;
            if stone.housed && !plan.shelters(lies.at) {
                stone.housed = false;
                stone.skins.iter_mut().for_each(Skin::leave_hall);
                self.batches[stone.slot / BATCH].stale = true;
            }
            let step: V3 = std::array::from_fn(|k| lies.at[k] - stone.lies.at[k]);
            if stone.step[2] < -0.035 && step[2] > 0.4 * stone.step[2] {
                // It fell, and does not any more.
                let weight: f32 = lies.pieces.iter().map(|p| p.mass(plan)).sum();
                let size = 0.26 + 0.11 * weight.cbrt().min(14.);
                let of = lies.pieces[0].seat(plan).material;
                let blow = Blow::new(lies.at, size, of);
                blows.push(Blow { weight, ..blow });
            }
            stone.step = step;
            stone.lies = lies;
            let (at, turn) = stones::pose(stone.center, &stone.lies);
            let joint = self.batches[stone.slot / BATCH].joints[stone.slot % BATCH];
            let item = gpu.scene_mut().get_mut(joint).map_err(|e| e.to_string())?;
            item.position = Vector3::from_array(at.map(f64::from));
            item.quaternion = Quaternion::from_array(turn.map(f64::from));
            item.scale = Vector3::new(1., 1., 1.);
        }
        for batch in self.batches.iter_mut().filter(|b| b.stale) {
            batch.draw(gpu, parent, looks, &self.loose)?;
        }
        self.litter.stale |= moved && self.loose.values().all(|s| s.still);
        if !std::mem::replace(&mut self.told, true) {
            blows.clear();
        }
        Ok(blows)
    }
}

/// Whether a point lies in a rectangle, or no further than a `radius` beside it.
fn holds([lo, hi]: &Area, at: [f32; 2], radius: f32) -> bool {
    (0..2).all(|k| (lo[k] - radius..hi[k] + radius).contains(&at[k]))
}

/// For each hall how much is left of what was built above its ceiling.
fn dry(plan: &Plan, standing: &[Piece]) -> Vec<f32> {
    let share = |hall: &Hall| {
        let ends: Vec<_> = plan.ends(hall).collect();
        let above = |p: &Piece| {
            let [lo, hi] = plan.box_of(p.seat(plan));
            ends.iter()
                .any(|[from, to]| hi[2] > to[2] && (0..2).all(|k| lo[k] < to[k] && hi[k] > from[k]))
        };
        let left = standing.iter().filter(|p| above(p));
        let left: f32 = left.map(|p| p.mass(plan)).sum();
        let whole = (0..plan.seats.len() as u16).map(|s| plan.whole(s));
        let all: f32 = whole.filter(above).map(|p| p.mass(plan)).sum();
        left / all.max(1.)
    };
    plan.halls.iter().map(share).collect()
}

/// The most puffs of dust at a time.
const PUFFS: usize = 28;

/// Dust and chips. A few puffs take turns, in whichever room stone breaks.
pub(super) struct Dust {
    pub(super) material: Arc<Material>,
    cards: Arc<BufferGeometry>,
    /// With when they are gone, and how large they are.
    puffs: Vec<(Object3D, f32, f32)>,
    count: u32,
}

impl Dust {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let source = [
            include_str!("climate.wgsl"),
            include_str!("wood/light.wgsl"),
            include_str!("ruin/dust.wgsl"),
        ]
        .join("\n");
        let program = ShaderProgram::new(gpu.renderer(), &source, &[climate])
            .await
            .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        let p = &mut mat.properties;
        p.transparent = true;
        p.vertex_colors = true;
        p.blending = Some(over());
        p.depth_write = false;
        p.force_single_pass = true;
        p.side = Side::Double;
        p.fog = false;
        p.vertex_program = Some(Arc::new(program));
        // The first number tells dust from chips.
        let anchors = (0..26_i32).map(|i| {
            let [a, b, c] =
                [1, 2, 3].map(|k| game_sim::grid::unit(game_sim::grid::mix(9173, k, i, 0)));
            [if i < 12 { 0.6 * a } else { 0.6 + 0.4 * a }, b, c]
        });
        let mut cards = environment::cards(anchors)?;
        let colors = (0..26)
            .flat_map(|i| {
                let roll = |k| game_sim::grid::unit(game_sim::grid::mix(7919, k, i, 0));
                let color = [if i < 12 { roll(1) } else { -1. }, roll(2), roll(3)];
                [color; 4].concat()
            })
            .collect();
        set_colors(&mut cards, colors)?;
        Ok(Self {
            material: Arc::new(Material::Basic(mat)),
            cards: Arc::new(cards),
            puffs: Vec::with_capacity(PUFFS),
            count: 0,
        })
    }

    /// Raise dust in a room, `now` in the time of the shaders.
    pub fn raise(
        &mut self,
        gpu: &mut GpuApp,
        room: Object3D,
        blows: &[Blow],
        now: f32,
        ground: impl Fn(f32, f32) -> f32,
    ) -> Result<(), String> {
        // A collapse is one cloud: only the largest of its blows are drawn,
        // and they never take the place of a larger one.
        let mut biggest: [Option<&Blow>; 8] = [None; 8];
        for blow in blows {
            let index = biggest.partition_point(|old| {
                old.is_some_and(|old| old.size.total_cmp(&blow.size).is_ge())
            });
            if index < biggest.len() {
                biggest.copy_within(index..7, index + 1);
                biggest[index] = Some(blow);
            }
        }
        for blow in biggest.into_iter().flatten() {
            if self.puffs.len() >= PUFFS {
                self.puffs.sort_by(|a, b| b.2.total_cmp(&a.2));
                let Some((old, ..)) = self.puffs.pop_if(|p| p.2 <= blow.size) else {
                    break;
                };
                // Its room may be gone, and it with that.
                let _ = gpu.scene_mut().dispose(old);
            }
            self.count += 1;
            let [x, y, z] = blow.at;
            let key = game_sim::grid::unit(game_sim::grid::hash32(self.count));
            let mut material = Arc::clone(&self.material);
            let uniforms = &mut Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms;
            uniforms[0] = [now + blow.after, blow.size, z - ground(x, y), key];
            let [nx, ny, nz] = blow.normal;
            // Smoke rises.
            let rises = if matches!(blow.of, Hit::Burn) {
                0.45
            } else {
                0.
            };
            uniforms[1] = [nx, nz, ny, rises];
            [uniforms[2], uniforms[3]] = blow.looks();
            if let Hit::Earth { ceiling: Some(lid) } = blow.of {
                uniforms[4] = [lid - z, lid, 0., 0.];
            }
            let node = gpu
                .spawn_with_material(room, Arc::clone(&self.cards), material, Default::default())
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.name = "Dust".into();
            item.position = Vector3::new(f64::from(x), f64::from(z), f64::from(y));
            item.frustum_culled = false;
            item.receive_shadow = true;
            item.render_order = 14;
            let gone = now + blow.after + blow.lasts();
            self.puffs.push((node, gone, blow.size));
        }
        Ok(())
    }

    pub fn settle(&mut self, gpu: &mut GpuApp, now: f32) {
        self.puffs.retain(|&(old, gone, _)| {
            if gone < now {
                let _ = gpu.scene_mut().dispose(old);
            }
            gone >= now
        });
    }
}

/// The last step of what is laid `over` the rest, which is in the haze already.
pub(super) const CLEARED: &str = "fn transform_output(c:vec4<f32>)->vec4<f32>{
    let p=fragment_surface.position;
    let thick=smoothstep(climate.fog.x,climate.fog.y,-fragment_surface.view_position.z);
    let far=select(lost(distance(p,u.camera.xyz),p.y),1.,climate.caves[0].z>1.5);
    return c*(1.-thick*far)*present(p);
}";

/// Laid over what is there, with its alpha in its colour already.
pub(super) fn over() -> wgpu::BlendState {
    let over = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState {
        color: over,
        alpha: over,
    }
}

/// How pieces look, and how those of a town do. Its walls show many pieces
/// each, which takes as much shader again as all the rest.
pub(super) async fn looks(
    gpu: &GpuApp,
    lit: local_lights::Bindings<'_>,
    pages: &GpuBuffer,
) -> Result<[Looks; 2], String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("stone.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("ruin/cut.wgsl"),
        include_str!("ruin/rooms.wgsl"),
        include_str!("sunlight.wgsl"),
        distributed_game_three::gpu::SHADOW_PAYLOAD_WGSL,
        include_str!("ruin/stones.wgsl"),
    ]
    .join("\n");
    let made = [
        &crate::architecture::letters::shader(),
        include_str!("ruin/materials.wgsl"),
        include_str!("ruin/rubble.wgsl"),
        include_str!("ruin/ashlar.wgsl"),
        include_str!("ruin/polished.wgsl"),
        include_str!("ruin/brick.wgsl"),
        include_str!("ruin/lumber.wgsl"),
        include_str!("ruin/lining.wgsl"),
        include_str!("ruin/roofing.wgsl"),
        include_str!("ruin/iron.wgsl"),
        include_str!("ruin/goods.wgsl"),
        include_str!("ruin/workshop.wgsl"),
    ]
    .join("\n");
    let surface = local_lights::surface(1, "");
    let program = async |made: &str, facade: bool| {
        ShaderProgram::with_surface(
            gpu.renderer(),
            &graphics::guide_surface(&format!("const FACADE:bool={facade};\n{source}{made}")),
            &surface,
            &graphics::guide_output(AIR),
            &lit,
            &[],
        )
        .await
        .map(Arc::new)
        .map_err(|e| e.to_string())
    };
    // Each has only stubs of what no piece of it is made of.
    let plain = [
        &made,
        include_str!("ruin/village.wgsl"),
        "fn front(c:Cut,material:i32)->Finish{return iron(c);}",
    ];
    let town = [
        &made,
        include_str!("ruin/laid.wgsl"),
        include_str!("ruin/street.wgsl"),
        "fn canvas(c:Cut)->Finish{return iron(c);}
        fn daub(c:Cut)->Finish{return iron(c);}
        fn greyed(c:Cut,wood:vec4<f32>,g:Grain,heart:vec2<f32>)->Finish{return iron(c);}
        fn silvered(c:Cut,wood:vec4<f32>)->vec4<f32>{return wood;}",
    ];
    let (plain, town, litter) = (
        program(&plain.concat(), false).await?,
        program(&town.concat(), true).await?,
        program(include_str!("ruin/litter.wgsl"), false).await?,
    );
    let shadow = ShadowProgram::new(
        gpu.renderer(),
        "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
        fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}",
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
    mat.properties.vertex_colors = true;
    mat.properties.fog = false;
    let mut powder = mat.clone();
    powder.properties.transparent = true;
    powder.properties.depth_write = false;
    // It lies on what is no thicker than it.
    powder.properties.polygon_offset = Some((-2., -8));
    // The view may open it (`solid`).
    mat.properties.alpha_test = 0.5;
    mat.properties.shadow_program = Some(Arc::new(shadow));
    // Behind the back of a stone, light would get in along the floor.
    mat.properties.shadow_side = Some(Side::Front);

    let source = [
        include_str!("climate.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("aurora.wgsl"),
        &panorama::shader(1),
        include_str!("water/sky.wgsl"),
        include_str!("wood/light.wgsl"),
        include_str!("ruin/cut.wgsl"),
        include_str!("ruin/rooms.wgsl"),
        include_str!("ruin/glazing.wgsl"),
    ]
    .join("\n");
    let program = ShaderProgram::with_surface(
        gpu.renderer(),
        &source,
        "fn transform_surface(s:VertexOut,l:LitSurface)->LitSurface{return l;}",
        CLEARED,
        &[lit[0], pages],
        &[],
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut clear = MeshBasicMaterial::default();
    let p = &mut clear.properties;
    p.vertex_colors = true;
    p.fog = false;
    p.transparent = true;
    p.blending = Some(over());
    p.depth_write = false;
    p.force_single_pass = true;
    p.vertex_program = Some(Arc::new(program));
    let clear = Arc::new(Material::Basic(clear));
    powder.properties.vertex_program = Some(litter);
    let powder = Arc::new(Material::Standard(powder));
    Ok([(plain, false), (town, true)].map(|(program, facade)| {
        let mut solid = mat.clone();
        solid.properties.vertex_colors = !facade;
        solid.properties.vertex_program = Some(program);
        let solid = Arc::new(Material::Standard(solid));
        [solid, Arc::clone(&clear), Arc::clone(&powder)]
    }))
}
