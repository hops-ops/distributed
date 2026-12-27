//! The pieces of an old wall or a cottage: parts of what stands, and batches of
//! what came loose. Their shapes are `architecture::stones`.
use super::*;
use crate::architecture::stones::{self, Skin};
use distributed_game_three::{
    three_rs_wasm::{
        deformation, material::MeshStandardMaterial, math::Matrix4, shadow::ShadowProgram,
    },
    wgpu,
};
use distributed_game_world::masonry::{center, moved, wire, Frame, Hall, Loose, Piece, Plan, V3};

/// How many loose stones are drawn as one.
const BATCH: usize = 32;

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

/// Where stone broke or fell hard just now, or where a blow lands.
#[derive(Default)]
pub(super) struct Blow {
    /// Room-local, z up.
    pub at: V3,
    /// How far its dust goes (m).
    pub size: f32,
    /// Out of what was hit, and what flies along that with the dust.
    pub normal: V3,
    pub flies: Flies,
    /// In how many seconds.
    pub after: f32,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Flies {
    #[default]
    Chips,
    Sparks,
    Splinters,
    Earth,
    Spray,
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
                flies: if stone {
                    Flies::Chips
                } else {
                    Flies::Splinters
                },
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
    skin: Skin,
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
    node: Option<Object3D>,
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
            node: None,
            stones: [None; BATCH],
            stale: false,
        })
    }

    fn draw(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        material: &Arc<Material>,
        loose: &BTreeMap<u32, Stone>,
    ) -> Result<(), String> {
        if let Some(old) = self.node.take() {
            gpu.dispose(old).map_err(|e| e.to_string())?;
        }
        let mut skin = Skin::default();
        let mut joint = Vec::new();
        for (i, id) in self.stones.iter().enumerate() {
            let Some(stone) = id.and_then(|id| loose.get(&id)) else {
                continue;
            };
            skin.join(&stone.skin);
            joint.resize(skin.positions.len() / 3, [i as f32, 0., 0., 0.]);
        }
        let weight = vec![[1., 0., 0., 0.]; joint.len()];
        self.node = put(
            gpu,
            parent,
            material,
            skin,
            &[("skinIndex", joint), ("skinWeight", weight)],
        )?;
        if let Some(node) = self.node {
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.skin = Some(deformation::Skin {
                joints: self.joints.clone(),
                inverse_bind_matrices: vec![Matrix4::IDENTITY; BATCH],
            });
            // Its bounds are those of the wall that the stones were in.
            item.frustum_culled = false;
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

pub(super) struct Ruin {
    pub plan: Plan,
    /// For each seat those that touch it.
    beside: Vec<Vec<u16>>,
    /// For each hall how much is left of what keeps it dry.
    dry: Vec<f32>,
    pub damage: Vec<u8>,
    standing: Vec<Piece>,
    parts: Vec<Part>,
    /// Whether they are drawn for someone far away.
    far: bool,
    /// The ground that it was built on: lowest and highest x and y.
    ground: Vec<[[f32; 2]; 2]>,
    loose: BTreeMap<u32, Stone>,
    batches: Vec<Batch>,
    /// Whether any news came yet. What broke before that raises no dust.
    told: bool,
}

/// Four numbers for each corner, by name.
type Extra<'a> = (&'a str, Vec<[f32; 4]>);

fn mesh(skin: Skin, extra: &[Extra]) -> Result<Arc<BufferGeometry>, String> {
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

fn put(
    gpu: &mut GpuApp,
    parent: Object3D,
    material: &Arc<Material>,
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
            Arc::clone(material),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.name = "Stones".into();
    item.cast_shadow = true;
    item.receive_shadow = true;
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
        Self {
            ground: ground.map(|b| b.map(|[x, y, _]| [x, y])).collect(),
            parts: places.chunks(2).map(part).collect(),
            standing,
            beside: plan.neighbours(),
            dry: vec![1.; plan.halls.len()],
            plan,
            far: true,
            damage: Vec::new(),
            loose: BTreeMap::new(),
            batches: Vec::new(),
            told: false,
        }
    }

    // Moving stones have joints and can leave the bounds of their original
    // wall. Only standing sections have stable room-space strip bounds.
    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        self.parts.iter().filter_map(|p| p.surface.as_ref())
    }

    /// Draw some of what stands anew where it changed, or where the `eye`, in the
    /// frame of `parent`, came close or went away. A whole wall is more than a frame has time for, and
    /// until then a stone that came out of it is drawn twice in one place.
    pub fn mend(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        material: &Arc<Material>,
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
                part.stale |= part.places.iter().any(|place| place.0 != u16::MAX);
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
            part.surface = put(gpu, parent, material, skin, &[])?
                .map(|node| clip::Surface::mounted(gpu, node))
                .transpose()?;
            part.stale = false;
        }
        Ok(())
    }

    /// Whether it is wood that is at a point of the room.
    pub fn wood(&self, at: V3) -> bool {
        let there = |piece: &Piece, at: V3| {
            let at = self.plan.frame(piece).find(at);
            let [lo, hi] = piece.bounds(&self.plan);
            piece.seat(&self.plan).material.is_wood()
                && (0..3).all(|k| (lo[k] - 0.03..hi[k] + 0.03).contains(&at[k]))
        };
        let lies = |stone: &Stone| {
            let Loose {
                at: to,
                turn,
                pieces,
            } = &stone.lies;
            let built = moved(&self.plan, pieces, *to, *turn).find(at);
            pieces.iter().any(|p| there(p, built))
        };
        self.standing.iter().any(|p| there(p, at)) || self.loose.values().any(lies)
    }

    /// Corners of all faces of what stands, across from the first one last.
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
                    [x, z, -y]
                })
            })
        })
    }

    /// The hall closest to the middle of a room that lies so far away, for
    /// climate.wgsl.
    pub fn house(&self, away: [f32; 2]) -> Option<environment::House> {
        let frame = &self.plan.frames[0];
        let halls = self.plan.halls.iter().zip(&self.dry).map(|(hall, dry)| {
            let [from, to] =
                [hall.from, hall.to].map(|p| frame.place(p.map(|v| f32::from(v) * 1e-3)));
            let x = [from[0] + away[0], to[0] + away[0]];
            let z = [away[1] - from[1], away[1] - to[1]];
            let [w, e] = [x[0].min(x[1]), x[0].max(x[1])];
            let [n, s] = [z[0].min(z[1]), z[0].max(z[1])];
            let far = w.max(-e).max(0.).hypot(n.max(-s).max(0.));
            (far, [[w, n, e, s], [to[2], *dry, from[2], hall.pitch]])
        });
        halls.min_by(|a, b| a.0.total_cmp(&b.0)).map(|h| h.1)
    }

    /// Whether something this wide would grow into the wall as it was built.
    pub fn covers(&self, at: [f32; 2], radius: f32) -> bool {
        let near = |[lo, hi]: &[[f32; 2]; 2]| {
            (0..2).all(|k| (lo[k] - radius..hi[k] + radius).contains(&at[k]))
        };
        self.ground.iter().any(near)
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
        material: &Arc<Material>,
        news: &News,
    ) -> Result<Vec<Blow>, String> {
        let plan = &self.plan;
        let mut blows = Vec::new();
        if self.damage != news.damage {
            self.damage.clone_from(&news.damage);
            let standing = wire::unpack_damage(plan, &news.damage);
            let before = std::mem::replace(&mut self.standing, standing);
            let differs = |a: &[Piece], b: &[Piece]| -> Vec<usize> {
                let gone = a.iter().filter(|p| !b.contains(p));
                gone.map(|p| usize::from(p.seat)).collect()
            };
            let mut changed = differs(&before, &self.standing);
            changed.extend(differs(&self.standing, &before));
            // What was behind them shows now.
            let behind: Vec<_> = changed.iter().flat_map(|&s| &self.beside[s]).collect();
            changed.extend(behind.into_iter().map(|&s| usize::from(s)));
            changed.sort_unstable();
            changed.dedup();
            for piece in before.iter().filter(|p| !self.standing.contains(p)) {
                // Chipped where it stands, or out of its seat.
                let mut lost = *piece;
                for left in self.standing.iter().filter(|p| p.seat == piece.seat) {
                    left.cells.iter().for_each(|i| lost.cells.take(i));
                }
                let count = lost.cells.count();
                if count > 0 {
                    blows.push(Blow {
                        at: lost.center(plan),
                        size: 0.22 + 0.05 * (count as f32).sqrt(),
                        ..Default::default()
                    });
                }
            }
            self.dry = dry(plan, &self.standing);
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
                let stone = Stone {
                    told: told.pieces.clone(),
                    skin: Skin::cluster(plan, &lies.pieces),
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
                blows.push(Blow {
                    at: lies.at,
                    size: 0.30 + 0.03 * (lies.pieces.len() as f32).min(12.),
                    ..Default::default()
                });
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
            batch.draw(gpu, parent, material, &self.loose)?;
        }
        if !std::mem::replace(&mut self.told, true) {
            blows.clear();
        }
        Ok(blows)
    }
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
        let over = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        p.blending = Some(wgpu::BlendState {
            color: over,
            alpha: over,
        });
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
            uniforms[1] = [nx, nz, ny, f32::from(blow.flies as u8)];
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

pub(super) async fn material(
    gpu: &GpuApp,
    climate: &GpuBuffer,
    maps: &super::synth6k::Maps,
) -> Result<Arc<Material>, String> {
    let source = [
        include_str!("climate.wgsl"),
        include_str!("stone.wgsl"),
        include_str!("sight.wgsl"),
        include_str!("ruin/cut.wgsl"),
        include_str!("ruin/stones.wgsl"),
        include_str!("ruin/rubble.wgsl"),
        include_str!("ruin/ashlar.wgsl"),
        include_str!("ruin/polished.wgsl"),
        include_str!("ruin/brick.wgsl"),
        include_str!("ruin/lumber.wgsl"),
        include_str!("ruin/lining.wgsl"),
        include_str!("ruin/roofing.wgsl"),
        include_str!("ruin/glazing.wgsl"),
    ]
    .join("\n");
    let program = ShaderProgram::with_surface_texture_types(
        gpu.renderer(),
        &source,
        include_str!("cavern.wgsl"),
        "fn transform_output(c:vec4<f32>)->vec4<f32>{return c;}",
        &[climate],
        &[(&maps.atlas.view, &maps.atlas.sampler)],
        &[wgpu::TextureViewDimension::D2Array],
        &[wgpu::TextureSampleType::Float { filterable: true }],
    )
    .await
    .map_err(|e| e.to_string())?;
    let shadow = ShadowProgram::new(
        gpu.renderer(),
        "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
        fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}",
    )
    .await
    .map_err(|e| e.to_string())?;
    let mut mat = MeshStandardMaterial::default();
    mat.properties.vertex_colors = true;
    mat.properties.vertex_uniforms[0][0] = 0.;
    mat.properties.vertex_program = Some(Arc::new(program));
    mat.properties.shadow_program = Some(Arc::new(shadow));
    Ok(Arc::new(Material::Standard(mat)))
}
