//! The stones of an old wall: parts of what stands, and batches of what came
//! loose. Their shapes are `architecture::stones`.
use super::*;
use crate::architecture::stones::{self, Skin};
use distributed_game_three::{
    three_rs_wasm::{
        deformation, material::MeshStandardMaterial, math::Matrix4, shadow::ShadowProgram,
    },
    wgpu,
};
use distributed_game_world::masonry::{center, wire, Loose, Piece, Plan, CELL, V3};
use std::ops::Range;

/// Length of the parts that a wall is drawn in, in cells.
const PART: usize = 20;
/// How many loose stones are drawn as one.
const BATCH: usize = 32;

/// How a room's wall is now, as its authority tells.
#[derive(Clone, Deserialize)]
pub(super) struct News {
    pub rx: i32,
    pub ry: i32,
    damage: Vec<u8>,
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
    pub fn report(&self, seed: u32, plan: &Plan) -> game_sim::mobpit::ruin::PiecesReport {
        let mut loose = Vec::new();
        for told in self.loose.iter().filter(|t| t.still) {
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
            loose,
        }
    }
}

/// Where stone broke or fell hard just now.
pub(super) struct Blow {
    /// Room-local, z up.
    at: V3,
    /// How far its dust goes (m).
    size: f32,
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
        drop_node(gpu, &mut self.node)?;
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

/// A stretch of what stands.
struct Part {
    along: Range<i32>,
    node: Option<Object3D>,
    stale: bool,
}

pub(super) struct Ruin {
    pub plan: Plan,
    damage: Vec<u8>,
    standing: Vec<Piece>,
    parts: Vec<Part>,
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

fn drop_node(gpu: &mut GpuApp, node: &mut Option<Object3D>) -> Result<(), String> {
    match node.take() {
        Some(node) => gpu.scene_mut().dispose(node).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

impl Ruin {
    pub fn new(plan: Plan) -> Self {
        let begins = plan.seats.iter().map(|s| i32::from(s.at[0]));
        let from = begins.clone().min().unwrap_or(0);
        let until = begins.max().unwrap_or(0) + 1;
        let part = |x| Part {
            along: x..x + PART as i32,
            node: None,
            stale: true,
        };
        Self {
            standing: wire::unpack_damage(&plan, &[]),
            parts: (from..until).step_by(PART).map(part).collect(),
            plan,
            damage: Vec::new(),
            loose: BTreeMap::new(),
            batches: Vec::new(),
            told: false,
        }
    }

    /// Draw some of what stands anew where it changed. A whole wall is more
    /// than a frame has time for, and until then a stone that came out of it is
    /// drawn twice in one place.
    pub fn mend(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        material: &Arc<Material>,
    ) -> Result<(), String> {
        for part in self.parts.iter_mut().filter(|p| p.stale).take(2) {
            drop_node(gpu, &mut part.node)?;
            let skin = Skin::part(&self.plan, &self.standing, part.along.clone());
            part.node = put(gpu, parent, material, skin, &[])?;
            part.stale = false;
        }
        Ok(())
    }

    /// Whether something this wide would grow into the wall as it was built.
    pub fn covers(&self, at: [f32; 2], radius: f32) -> bool {
        self.plan.seats.iter().any(|seat| {
            let lo = self.plan.corner(seat.at);
            (0..2).all(|k| {
                let hi = lo[k] + f32::from(seat.size[k]) * CELL;
                (lo[k] - radius..hi + radius).contains(&at[k])
            })
        })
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
            // Where the two differ, and as far as mortar reaches from there.
            let differs = |a: &[Piece], b: &[Piece]| -> Vec<i32> {
                a.iter()
                    .filter(|p| !b.contains(p))
                    .map(|p| i32::from(plan.seats[usize::from(p.seat)].at[0]))
                    .collect()
            };
            let mut changed = differs(&before, &self.standing);
            changed.extend(differs(&self.standing, &before));
            for piece in before.iter().filter(|p| !self.standing.contains(p)) {
                // Chipped where it stands, or out of its seat.
                let left = self.standing.iter().filter(|p| p.seat == piece.seat);
                let left: usize = left.map(|p| p.cells.count()).sum();
                let lost = piece.cells.count().saturating_sub(left) as f32;
                blows.push(Blow {
                    at: piece.center(plan),
                    size: 0.22 + 0.05 * lost.sqrt(),
                });
            }
            for part in &mut self.parts {
                let near = part.along.start - 12..part.along.end + 1;
                part.stale |= changed.iter().any(|x| near.contains(x));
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
                let batch = &mut self.batches[stone.slot / BATCH];
                batch.stones[stone.slot % BATCH] = None;
                batch.stale = true;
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
                    None => self
                        .batches
                        .iter()
                        .flat_map(|b| b.stones)
                        .position(|s| s.is_none())
                        .unwrap_or(self.batches.len() * BATCH),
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
                });
            }
            stone.step = step;
            stone.lies = lies;
            let (at, turn) = stones::pose(stone.center, &stone.lies);
            let joint = self.batches[stone.slot / BATCH].joints[stone.slot % BATCH];
            let item = gpu.scene_mut().get_mut(joint).map_err(|e| e.to_string())?;
            item.position = Vector3::from_array(at.map(f64::from));
            item.quaternion = Quaternion::from_array(turn.map(f64::from));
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

/// The most puffs of dust at a time.
const PUFFS: usize = 28;

/// Dust and chips. A few puffs take turns, in whichever room stone breaks.
pub(super) struct Dust {
    material: Arc<Material>,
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
            Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms[0] = [now, blow.size, z - ground(x, y), key];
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
        include_str!("ruin/stones.wgsl"),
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
