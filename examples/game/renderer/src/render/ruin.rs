//! The pieces of an old wall or a cottage: parts of what stands, and batches of
//! what came loose. Their shapes are `architecture::stones`.
use super::*;
use crate::architecture::stones::{self, Skin, CLEAR};
use distributed_game_three::{
    three_rs_wasm::{
        deformation, material::MeshStandardMaterial, math::Matrix4, shadow::ShadowProgram,
    },
    wgpu,
};
use distributed_game_world::masonry::{
    center,
    daylight::{Dawn, Daylight, ALL},
    moved, wire, Breaks, Building, Cells, Frame, Hall, Loose, Piece, Plan, V3,
};
use std::collections::BTreeSet;

/// How many loose stones are drawn as one.
const BATCH: usize = 32;

/// From how many places of a hall one looks for its light in a frame.
const LOOKS: usize = 50;

/// How far from the walls of a house plants begin (m).
const YARD: f32 = 1.;
/// From how far away nobody can tell the two shapes of a part apart (m), and
/// how much closer one has to come for the finer one.
const FAR: f64 = 12.;
const BACK: f64 = 2.;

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
    fn lies(&self, plan: &Plan) -> Option<Loose> {
        let long = self.turn.iter().map(|v| v * v).sum::<f32>().sqrt();
        (long > 0.5).then_some(Loose {
            at: self.at,
            turn: self.turn.map(|v| v / long),
            pieces: wire::unpack(plan, &self.pieces)?,
        })
    }
}

impl News {
    /// What a player collides with in this room.
    pub fn report(&self, seed: u32, plan: Option<&Plan>) -> game_sim::mobpit::ruin::PiecesReport {
        let mut loose = Vec::new();
        for told in self.loose.iter().filter(|t| t.still) {
            let Some(plan) = plan else { break };
            if let Some(pieces) = wire::unpack(plan, &told.pieces) {
                let lies = Loose {
                    at: told.at,
                    turn: told.turn,
                    pieces,
                };
                wire::pack_loose(plan, &lies, &mut loose);
            }
        }
        game_sim::mobpit::ruin::PiecesReport {
            seed,
            x: self.rx,
            y: self.ry,
            damage: self.damage.clone(),
            city: self.city.clone(),
            parking: self.parking.clone(),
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
}

/// What a blow or a charge hits.
#[derive(Clone, Copy)]
pub(super) enum Hit {
    Piece(Substance),
    Earth,
    Water,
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
        }
    }

    /// Colour of the dust and how thick it is, and colour of the bits and what
    /// they are, for dust.wgsl.
    fn looks(&self) -> [[f32; 4]; 2] {
        use Substance::*;
        let of = match self.of {
            Hit::Piece(of) => of,
            // The shader has their colours.
            Hit::Earth => return [[1.; 4], [1., 1., 1., f32::from(Bits::Earth as u8)]],
            Hit::Water => return [[1.; 4], [1., 1., 1., f32::from(Bits::Spray as u8)]],
        };
        let ([r, g, b], thick, [u, v, w], bits) = match of {
            Sandstone => ([0.76, 0.69, 0.57], 1., [0.55, 0.45, 0.33], Bits::Chips),
            Granite | Worktop => ([0.66, 0.65, 0.64], 0.8, [0.42, 0.41, 0.40], Bits::Chips),
            Limestone => ([0.79, 0.76, 0.69], 1., [0.66, 0.61, 0.51], Bits::Chips),
            Marble => ([0.88, 0.87, 0.85], 0.9, [0.82, 0.81, 0.78], Bits::Chips),
            Concrete => ([0.70, 0.69, 0.67], 1.1, [0.50, 0.49, 0.47], Bits::Chips),
            Slate => ([0.45, 0.47, 0.50], 0.4, [0.20, 0.22, 0.25], Bits::Chips),
            Brick | Tile => ([0.71, 0.50, 0.41], 1., [0.50, 0.20, 0.12], Bits::Chips),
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
            Iron => ([0.40, 0.30, 0.24], 0.15, [0.20, 0.15, 0.12], Bits::Chips),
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

/// How solid pieces look, and how glass does.
pub(super) type Looks = [Arc<Material>; 2];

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
            *node = put(gpu, parent, looks, clear == 1, skin, &extra)?;
            if let Some(node) = *node {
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

/// Some of what stands.
struct Part {
    places: Vec<stones::Place>,
    surface: Option<clip::Surface>,
    stale: bool,
}

/// The light in a hall.
struct Light {
    now: Option<Daylight>,
    /// What is worked out to take its place.
    next: Option<Dawn>,
    /// Whether something broke since that was begun.
    stale: bool,
}

pub(super) struct Ruin {
    pub plan: Plan,
    /// For each seat those that touch it.
    beside: Vec<Vec<u16>>,
    /// For each hall how much is left of what keeps it dry.
    dry: Vec<f32>,
    light: Vec<Light>,
    pub damage: Vec<u8>,
    standing: Vec<Piece>,
    parts: Vec<Part>,
    /// Whether they are drawn for someone far away.
    far: bool,
    /// The ground that it was built on: lowest and highest x and y.
    ground: Vec<[[f32; 2]; 2]>,
    /// The same of what fell and lies still, and how often that changed. Nothing
    /// grows there.
    pub rubble: Vec<[[f32; 2]; 2]>,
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
    let mut mesh = attribute_mesh(skin.positions, skin.uv, skin.indices)?;
    let extra = extra
        .iter()
        .map(|(name, data)| (*name, data.as_flattened().to_vec(), 4));
    for (name, data, width) in [
        ("normal", skin.normals, 3),
        ("uv1", skin.uv1, 2),
        ("uv2", skin.uv2, 2),
        ("color", skin.colors, 4),
    ]
    .into_iter()
    .chain(extra)
    {
        let data = BufferAttribute::new(data, width, false).map_err(|e| e.to_string())?;
        mesh.set_attribute(name, Attribute::F32(data));
    }
    Ok(Arc::new(mesh))
}

pub(super) fn put(
    gpu: &mut GpuApp,
    parent: Object3D,
    looks: &Looks,
    clear: bool,
    skin: Skin,
    extra: &[Extra],
) -> Result<Option<Object3D>, String> {
    if skin.indices.is_empty() {
        return Ok(None);
    }
    let node = gpu
        .spawn_with_material(
            parent,
            mesh(skin, extra)?,
            Arc::clone(&looks[usize::from(clear)]),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.name = if clear { "Panes" } else { "Stones" }.into();
    item.cast_shadow = !clear;
    item.receive_shadow = true;
    if clear {
        // After water and fire, before rain and dust.
        item.render_order = 7;
    }
    Ok(Some(node))
}

impl Ruin {
    pub fn has_seat(&self, seat: usize) -> bool {
        self.standing
            .iter()
            .any(|piece| usize::from(piece.seat) == seat)
    }

    pub fn new(plan: Plan) -> Self {
        // Two lattice sections fit the repair budget of one frame. Keep
        // their independent mortar masks but upload their faces together.
        let places: Vec<_> = stones::parts(&plan).into_iter().collect();
        let part = |places: &[stones::Place]| Part {
            places: places.to_vec(),
            surface: None,
            stale: true,
        };
        let standing = wire::unpack_damage(&plan, &[]);
        let still = Frame::level([0.; 3]);
        let lowest = |p: &&Piece| {
            let seat = &plan.seats[usize::from(p.seat)];
            seat.frame == 0 && seat.at[2] <= 0
        };
        let ground = standing.iter().filter(lowest);
        let ground = ground.flat_map(|p| p.boxes(&plan, &still));
        // Nor does anything grow where people live: between the outermost ends
        // of their rooms.
        let ends = plan.halls.iter().flat_map(|hall| [hall.from, hall.to]);
        let ends = ends.map(|p| plan.frames[0].place(p.map(|v| f32::from(v) * 1e-3)));
        let lived = ends.map(|p| [p; 2]).reduce(|[a, b], [p, q]| {
            let end =
                |a: V3, p: V3, of: fn(f32, f32) -> f32| std::array::from_fn(|k| of(a[k], p[k]));
            [end(a, p, f32::min), end(b, q, f32::max)]
        });
        Self {
            ground: ground
                .chain(lived)
                .map(|b| b.map(|[x, y, _]| [x, y]))
                .collect(),
            // Glass is drawn apart from the rest.
            parts: places
                .chunk_by(|a, b| (a.0 == CLEAR) == (b.0 == CLEAR))
                .flat_map(|alike| alike.chunks(2))
                .map(part)
                .collect(),
            standing,
            beside: plan.neighbours(),
            dry: vec![1.; plan.halls.len()],
            light: plan
                .halls
                .iter()
                .map(|_| Light {
                    now: None,
                    next: None,
                    stale: true,
                })
                .collect(),
            plan,
            far: true,
            damage: Vec::new(),
            rubble: Vec::new(),
            heaps: 0,
            loose: BTreeMap::new(),
            batches: Vec::new(),
            hearths: fire::Hearths::default(),
            lit: false,
            told: false,
        }
    }

    /// Whether all that stands was drawn at least once.
    pub fn built(&self) -> bool {
        self.parts.iter().all(|p| p.surface.is_some() || !p.stale)
    }

    // Moving stones have joints and can leave the bounds of their original
    // wall. Only standing sections have stable room-space strip bounds.
    // Light goes through glass, so that it is not among them.
    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        let solid = self.parts.iter().filter(|p| p.places[0].0 != CLEAR);
        solid.filter_map(|p| p.surface.as_ref())
    }

    /// Draw some of what stands anew where it changed, or where the `eye`, in the
    /// frame of `parent`, came close or went away, and then find some of the new light.
    /// A whole wall is more than a frame has time for, and until then a stone that came
    /// out of it is drawn twice in one place.
    pub fn mend(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        looks: &Looks,
        eye: Vector3,
    ) -> Result<(), String> {
        let range = if self.far { FAR - BACK } else { FAR };
        let planar = range * range - eye.y * eye.y;
        let far = planar < 0.
            || !self.ground.iter().any(|[lo, hi]| {
                let [x, z] = [(0, eye.x), (1, eye.z)].map(|(k, v)| {
                    let (lo, hi) = (f64::from(lo[k]), f64::from(hi[k]));
                    (lo - v).max(v - hi).max(0.)
                });
                x * x + z * z <= planar
            });
        if far != self.far {
            self.far = far;
            // What is dressed looks the same from there.
            for part in &mut self.parts {
                part.stale |= part.places.iter().any(|p| p.0 < CLEAR);
            }
        }
        if let Some(part) = self.parts.iter_mut().find(|p| p.stale) {
            if let Some(old) = part.surface.take() {
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
            let mut skin = Skin::default();
            for &place in &part.places {
                skin.add_part(&self.plan, &self.beside, &self.standing, place, self.far);
            }
            skin.blacken(&self.plan);
            let clear = part.places[0].0 == CLEAR;
            part.surface = put(gpu, parent, looks, clear, skin, &[])?
                .map(|node| clip::Surface::mounted(gpu, node))
                .transpose()?;
            part.stale = false;
        } else if let Some(i) = self.light.iter().position(|l| l.stale || l.next.is_some()) {
            let light = &mut self.light[i];
            if let Some(next) = &mut light.next {
                if let Some(now) = next.advance(LOOKS) {
                    light.now = Some(now);
                    light.next = None;
                }
            } else {
                let next = Dawn::new(&self.plan, &self.standing, &self.plan.halls[i]);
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
        let bowls = fires.map(|([x, y, z], radius)| FireBowl {
            origin: [x, z, y],
            radius,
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

    /// Whether a place in the room is in one of the halls.
    pub fn shelters(&self, at: V3) -> bool {
        let at = self.plan.frames[0].find(at);
        self.plan.halls.iter().any(|hall| hall.holds(at))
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

    /// Corners of all faces of what stands, across from the first one last. Like
    /// those of its mesh they are along x, up and along y.
    pub fn faces(&self) -> impl Iterator<Item = [V3; 4]> + '_ {
        self.standing.iter().flat_map(|piece| {
            let (ends, frame) = (piece.bounds(&self.plan), self.plan.frame(piece));
            (0..6).map(move |face| {
                let (axis, side) = (face / 2, face % 2);
                std::array::from_fn(|i| {
                    let mut at = ends[side];
                    at[(axis + 1) % 3] = ends[i & 1][(axis + 1) % 3];
                    at[(axis + 2) % 3] = ends[i >> 1][(axis + 2) % 3];
                    let [x, y, z] = frame.place(at);
                    [x, z, y]
                })
            })
        })
    }

    /// The hall closest to the middle of a room that lies so far away, and its
    /// walls for climate.wgsl.
    pub fn hall(&self, away: [f32; 2]) -> Option<(usize, [[f32; 4]; 2])> {
        let frame = &self.plan.frames[0];
        let halls = self.plan.halls.iter().zip(&self.dry).enumerate();
        let halls = halls.map(|(i, (hall, dry))| {
            let [from, to] =
                [hall.from, hall.to].map(|p| frame.place(p.map(|v| f32::from(v) * 1e-3)));
            let x = [from[0] + away[0], to[0] + away[0]];
            let z = [away[1] - from[1], away[1] - to[1]];
            let [w, e] = [x[0].min(x[1]), x[0].max(x[1])];
            let [n, s] = [z[0].min(z[1]), z[0].max(z[1])];
            let far = w.max(-e).max(0.).hypot(n.max(-s).max(0.));
            (far, (i, [[w, n, e, s], [to[2], *dry, from[2], hall.pitch]]))
        });
        halls.min_by(|a, b| a.0.total_cmp(&b.0)).map(|h| h.1)
    }

    /// The light in a hall. That of the day is a part of what there is on the
    /// whole, but a cellar stays darker than a room. Then comes what falls out of it,
    /// how open its walls are, and where others stand within it.
    pub fn daylight(&mut self, hall: usize) -> impl Iterator<Item = [f32; 4]> + '_ {
        let light = &mut self.light[hall];
        if light.now.is_none() {
            // Someone is in there already.
            let hall = &self.plan.halls[hall];
            light.now = Some(Daylight::of(&self.plan, &self.standing, hall));
        }
        let all = light.now.as_ref();
        let (day, evening) = all.map_or((&[][..], &[][..]), |l| l.light.split_at(ALL));
        let glow = all.map_or(&[][..], |l| l.glow.as_chunks().0);
        let walls = all.map_or(&[][..], |l| l.walls.as_chunks().0);
        let apart = all.map_or(&[][..], |l| l.apart.as_chunks().0);
        let mean = day.iter().map(|l| l[0]).sum::<f32>() / ALL as f32;
        let day = day.iter().map(move |l| l.map(|v| v / mean.max(0.008)));
        day.chain(
            evening
                .iter()
                .chain(glow)
                .chain(walls)
                .chain(apart)
                .copied(),
        )
    }

    /// Where the hedges of a building like this one stand in the room.
    pub fn hedges(&self, what: Building) -> impl Iterator<Item = [[f32; 2]; 2]> + '_ {
        let place = |[x, y]: [f32; 2]| {
            let [x, y, _] = self.plan.frames[0].place([x, y, 0.]);
            [x, y]
        };
        what.hedges().iter().map(move |line| line.map(place))
    }

    /// Whether something this wide would grow into the wall as it was built.
    pub fn covers(&self, at: [f32; 2], radius: f32) -> bool {
        // Who lives in rooms keeps the way around them free.
        let yard = if self.plan.halls.is_empty() { 0. } else { YARD };
        self.ground.iter().any(|b| holds(b, at, radius + yard))
    }

    /// Whether a fallen stone lies at a point of the ground.
    pub fn buries(&self, at: [f32; 2]) -> bool {
        self.rubble.iter().any(|b| holds(b, at, 0.1))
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

    pub fn show(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        looks: &Looks,
        news: &News,
    ) -> Result<Vec<Blow>, String> {
        let plan = &self.plan;
        let mut blows = Vec::new();
        if self.damage != news.damage {
            self.damage.clone_from(&news.damage);
            let standing = wire::unpack_damage(plan, &news.damage);
            let now: BTreeSet<Piece> = standing.iter().copied().collect();
            let before: BTreeSet<Piece> = self.standing.iter().copied().collect();
            self.standing = standing;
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
            for (&seat, &cells) in lost.iter().filter(|(_, c)| c.count() > 0) {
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
            self.dry = dry(plan, &self.standing);
            self.light.iter_mut().for_each(|l| l.stale = true);
            self.lit = false;
            for part in &mut self.parts {
                let shows = |&seat: &usize| {
                    part.places
                        .iter()
                        .any(|&place| stones::shows_in(plan, &plan.seats[seat], place))
                };
                part.stale |= changed.iter().any(shows);
            }
        }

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
            let Some(lies) = told.lies(plan) else {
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
                    slot,
                };
                self.loose.insert(told.id, stone);
            }
            let Some(stone) = self.loose.get_mut(&told.id) else {
                continue;
            };
            let step: V3 = std::array::from_fn(|k| lies.at[k] - stone.lies.at[k]);
            if stone.step[2] < -0.035 && step[2] > 0.4 * stone.step[2] {
                // It fell, and does not any more.
                let size = 0.30 + 0.03 * (lies.pieces.len() as f32).min(12.);
                let of = lies.pieces[0].seat(plan).material;
                blows.push(Blow::new(lies.at, size, of));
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
        // Plants take long to grow anew: once, when everything came to rest.
        if news.loose.iter().all(|t| t.still) {
            let boxes = self.loose.values().flat_map(|s| s.lies.boxes(plan));
            let rubble: Vec<_> = boxes.map(|b| b.map(|[x, y, _]| [x, y])).collect();
            if self.rubble != rubble {
                self.rubble = rubble;
                self.heaps += 1;
            }
        }
        if !std::mem::replace(&mut self.told, true) {
            blows.clear();
        }
        Ok(blows)
    }
}

/// Whether a point lies in a rectangle, or no further than a `radius` beside it.
fn holds([lo, hi]: &[[f32; 2]; 2], at: [f32; 2], radius: f32) -> bool {
    (0..2).all(|k| (lo[k] - radius..hi[k] + radius).contains(&at[k]))
}

/// For each hall how much is left of what was built above its ceiling.
fn dry(plan: &Plan, standing: &[Piece]) -> Vec<f32> {
    let share = |hall: &Hall| {
        let ends =
            [hall.from, hall.to].map(|p| plan.frames[0].place(p.map(|v| f32::from(v) * 1e-3)));
        let above = |p: &Piece| {
            let [lo, hi] = plan.box_of(p.seat(plan));
            let over =
                |k: usize| lo[k] < ends[0][k].max(ends[1][k]) && hi[k] > ends[0][k].min(ends[1][k]);
            hi[2] > ends[1][2] && over(0) && over(1)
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
    /// Oldest first, with when they are gone.
    puffs: std::collections::VecDeque<(Object3D, f32)>,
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
            puffs: std::collections::VecDeque::new(),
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
        // A collapse is one cloud: only a few of its blows are drawn.
        for blow in blows.iter().step_by(blows.len().div_ceil(8).max(1)) {
            if self.puffs.len() >= PUFFS {
                if let Some((old, _)) = self.puffs.pop_front() {
                    // Its room may be gone, and it with that.
                    let _ = gpu.scene_mut().dispose(old);
                }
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
            uniforms[1] = [nx, nz, ny, 0.];
            [uniforms[2], uniforms[3]] = blow.looks();
            let node = gpu
                .spawn_with_material(room, Arc::clone(&self.cards), material, Default::default())
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.name = "Dust".into();
            item.position = Vector3::new(f64::from(x), f64::from(z), f64::from(y));
            item.frustum_culled = false;
            item.receive_shadow = true;
            item.render_order = 14;
            self.puffs.push_back((node, now + 3.));
        }
        Ok(())
    }

    pub fn settle(&mut self, gpu: &mut GpuApp, now: f32) {
        while self.puffs.front().is_some_and(|p| p.1 < now) {
            if let Some((old, _)) = self.puffs.pop_front() {
                let _ = gpu.scene_mut().dispose(old);
            }
        }
    }
}

/// The last step of what is laid `over` the rest: the renderer mixed its haze in as if
/// nothing were seen through it.
pub(super) const CLEARED: &str = "fn transform_output(c:vec4<f32>)->vec4<f32>{
    let deep=-fragment_surface.view_position.z;
    let haze=smoothstep(u.fog_params.y,u.fog_params.z,deep);
    return vec4(max(c.rgb-haze*u.fog_color.rgb,vec3(0.)),c.a*(1.-haze));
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
    climate: &GpuBuffer,
    pages: &GpuBuffer,
) -> Result<[Looks; 2], String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("stone.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("ruin/cut.wgsl"),
        include_str!("ruin/rooms.wgsl"),
        include_str!("sunlight.wgsl"),
        include_str!("ruin/stones.wgsl"),
        include_str!("ruin/rubble.wgsl"),
        include_str!("ruin/ashlar.wgsl"),
        include_str!("ruin/polished.wgsl"),
        include_str!("ruin/brick.wgsl"),
        include_str!("ruin/lumber.wgsl"),
        include_str!("ruin/lining.wgsl"),
        include_str!("ruin/roofing.wgsl"),
        include_str!("ruin/iron.wgsl"),
        include_str!("ruin/goods.wgsl"),
    ]
    .join("\n");
    let program = async |front: &str| {
        ShaderProgram::with_surface(
            gpu.renderer(),
            &(source.clone() + front),
            include_str!("cavern.wgsl"),
            "fn transform_output(c:vec4<f32>)->vec4<f32>{return c;}",
            &[climate],
            &[],
        )
        .await
        .map_err(|e| e.to_string())
    };
    let plain = program("fn front(c:Cut,material:i32)->Finish{return iron(c);}").await?;
    let town = [
        include_str!("ruin/laid.wgsl"),
        include_str!("ruin/street.wgsl"),
    ];
    let town = program(&town.concat()).await?;
    let shadow = ShadowProgram::new(
        gpu.renderer(),
        "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
        fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}",
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
    mat.properties.vertex_colors = true;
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
        &[climate, pages],
        &[],
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut clear = MeshBasicMaterial::default();
    let p = &mut clear.properties;
    p.vertex_colors = true;
    p.transparent = true;
    p.blending = Some(over());
    p.depth_write = false;
    p.force_single_pass = true;
    p.vertex_program = Some(Arc::new(program));
    let clear = Arc::new(Material::Basic(clear));
    Ok([plain, town].map(|program| {
        let mut solid = mat.clone();
        solid.properties.vertex_program = Some(Arc::new(program));
        [Arc::new(Material::Standard(solid)), Arc::clone(&clear)]
    }))
}
