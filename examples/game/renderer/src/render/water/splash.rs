//! What a thing that falls in throws up: ballistic droplets with their tiny reentry
//! rings, and a sheet of water that tears. Each is one instanced batch of fixed size.
use super::*;
use distributed_game_world::water::interaction::{SplashKind, Splashes, MAX_SPLASHES};

/// Crowns that stand at the same time.
const CROWNS: usize = 8;

pub(super) struct Batch {
    pub node: Object3D,
    buffer: GpuBuffer,
    bytes: Vec<u8>,
    record: usize,
}

impl Batch {
    /// Room for `most` instances of `geometry`, each with a record of `N` numbers.
    async fn prepare<const N: usize>(
        gpu: &GpuApp,
        climate: &GpuBuffer,
        source: &str,
        mut geometry: BufferGeometry,
        most: usize,
        name: &'static str,
    ) -> Result<Attach<Self>, String> {
        let record = 4 * N;
        let buffer = GpuBuffer::zeroed(gpu.renderer(), (most * record) as u64, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let source = format!("{}\n{source}", include_str!("../climate.wgsl"));
        let shader = ShaderProgram::new(gpu.renderer(), &source, &[climate, &buffer])
            .await
            .map_err(|e| e.to_string())?;
        let mut material = MeshBasicMaterial::default();
        material.properties.transparent = true;
        material.properties.force_single_pass = true;
        material.properties.depth_write = false;
        material.properties.side = Side::Double;
        material.properties.fog = true;
        material.properties.vertex_program = Some(Arc::new(shader));
        geometry.instance_count = Some(most as u32);
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let node = gpu
                .spawn_with_material(
                    root,
                    Arc::new(geometry),
                    Arc::new(Material::Basic(material)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let object = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            object.frustum_culled = false;
            object.render_order = 6;
            object.instance_count = Some(0);
            object.visible = false;
            object.name = name.into();
            Ok(Self {
                node,
                buffer,
                bytes: Vec::with_capacity(most * record),
                record,
            })
        }))
    }

    fn push<const N: usize>(&mut self, record: [f32; N]) {
        debug_assert_eq!(4 * N, self.record);
        self.bytes
            .extend(record.iter().flat_map(|value| value.to_le_bytes()));
    }

    /// Shows what was pushed since the last time.
    fn show(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        let count = (self.bytes.len() / self.record) as u32;
        if count > 0 {
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        self.bytes.clear();
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.visible = count > 0;
        node.instance_count = Some(count);
        Ok(())
    }
}

/// A closed strip round the place of the impact: `u` goes round it, `v` from the rim that
/// was thrown up first down to the water.
fn ring() -> Result<BufferGeometry, String> {
    const AROUND: u32 = 240;
    const DOWN: u32 = 14;
    let (mut uv, mut indices) = (Vec::new(), Vec::new());
    for i in 0..=AROUND {
        for j in 0..=DOWN {
            uv.extend([i as f32 / AROUND as f32, j as f32 / DOWN as f32]);
            if i < AROUND && j < DOWN {
                let a = i * (DOWN + 1) + j;
                let b = a + DOWN + 1;
                indices.extend([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }
    mesh_from(vec![0.; uv.len() / 2 * 3], uv, indices)
}

pub(super) struct Spray {
    pub drops: Batch,
    pub crowns: Batch,
}

impl Spray {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let (drops, crowns) = futures_util::try_join!(
            Batch::prepare::<12>(
                gpu,
                climate,
                include_str!("splash.wgsl"),
                environment::cards([[0., 0., 0.]])?,
                MAX_SPLASHES,
                "Water footfall spray",
            ),
            Batch::prepare::<12>(
                gpu,
                climate,
                include_str!("crown.wgsl"),
                ring()?,
                CROWNS,
                "Water thrown up in a sheet",
            ),
        )?;
        Ok(Box::new(move |gpu| {
            Ok(Self {
                drops: drops(gpu)?,
                crowns: crowns(gpu)?,
            })
        }))
    }

    pub fn draw(
        &mut self,
        gpu: &mut GpuApp,
        particles: &Splashes,
        impacts: &Impacts,
        time: f32,
        origin: (i32, i32),
        rooms: &HashMap<(i32, i32), RoomChunk>,
    ) -> Result<(), String> {
        let origin_phase =
            [origin.0, origin.1].map(|r| (r.rem_euclid(32) as f32 + 0.5) * ROOM_SIZE);
        // Where a place is as seen from the origin, the ground and the water there.
        let survey = |position: [f32; 2]| {
            let [x, z] = interaction::delta(position, origin_phase, PHASE_PERIOD);
            let [i, j] = [x, z].map(|v| (v / ROOM_SIZE).round() as i32);
            let room = rooms.get(&(origin.0.wrapping_add(i), origin.1.wrapping_add(j)))?;
            let local = [x - i as f32 * ROOM_SIZE, z - j as f32 * ROOM_SIZE];
            let (ground, _) = room.terrain.surface(local[0], local[1])?;
            Some((x, z, ground, room.stage(local)))
        };
        for p in particles.samples(time, PHASE_PERIOD) {
            let Some((x, z, ground, level)) = survey(p.position) else {
                continue;
            };
            let ring = p.kind == SplashKind::Ring;
            // A droplet may arc onto the shore, but its reentry ring
            // appears only where it actually intersects the water.
            if (ring && level - ground <= 0.015) || (!ring && p.height + p.radius < ground) {
                continue;
            }
            let [vx, vy, vz] = p.velocity;
            let kind = if ring { 1. } else { 0. };
            let y = if ring {
                level + 0.023
            } else {
                p.height + 0.012
            };
            let speed = (vx * vx + vy * vy + vz * vz).sqrt();
            let length = if ring {
                0.
            } else {
                (p.radius * 1.05 + speed * 0.014).min(p.radius * 2.9)
            };
            self.drops.push([
                x, y, -z, p.alpha, vx, vy, -vz, kind, p.radius, length, p.age, 0.,
            ]);
        }
        // A foot that is put down gently throws up no sheet.
        let crowns = contact::live_impacts(impacts, time)
            .filter(|(age, event)| *age < 1.2 && event.strength > 0.8)
            .take(CROWNS);
        for (age, event) in crowns {
            let Some((x, z, ground, level)) = survey(event.position) else {
                continue;
            };
            if level - ground < 0.05 {
                continue;
            }
            let [vx, vz] = event.velocity.map(|v| 0.15 * v);
            let seed = std::f32::consts::TAU * (event.born * 7.3).fract();
            let force = event.strength.min(4.).sqrt();
            self.crowns.push([
                x,
                level,
                -z,
                age,
                vx,
                -vz,
                event.radius,
                force,
                seed,
                0.,
                0.,
                0.,
            ]);
        }
        self.drops.show(gpu)?;
        self.crowns.show(gpu)
    }
}
