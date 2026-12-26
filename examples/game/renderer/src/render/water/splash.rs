//! One fixed-size instanced batch for ballistic water droplets and their
//! tiny reentry rings. Phase-space particles survive floating-origin rebases.
use super::*;
use distributed_game_world::water::interaction::{SplashKind, Splashes, MAX_SPLASHES};

const RECORD_BYTES: usize = 48;

pub(super) struct Spray {
    node: Object3D,
    buffer: GpuBuffer,
    bytes: Vec<u8>,
}

impl Spray {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let buffer = GpuBuffer::zeroed(
            gpu.renderer(),
            (MAX_SPLASHES * RECORD_BYTES) as u64,
            BufferAccess::Read,
        )
        .map_err(|e| e.to_string())?;
        let source = format!(
            "{}\n{}",
            include_str!("../climate.wgsl"),
            include_str!("splash.wgsl")
        );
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
        let mut geometry = environment::cards([[0., 0., 0.]])?;
        geometry.instance_count = Some(MAX_SPLASHES as u32);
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
            object.name = "Water footfall spray".into();
            Ok(Self {
                node,
                buffer,
                bytes: Vec::with_capacity(MAX_SPLASHES * RECORD_BYTES),
            })
        }))
    }

    pub fn draw(
        &mut self,
        gpu: &mut GpuApp,
        particles: &Splashes,
        time: f32,
        origin: (i32, i32),
        rooms: &HashMap<(i32, i32), RoomChunk>,
    ) -> Result<(), String> {
        self.bytes.clear();
        let origin_phase =
            [origin.0, origin.1].map(|r| (r.rem_euclid(32) as f32 + 0.5) * ROOM_SIZE);
        for p in particles.samples(time, PHASE_PERIOD) {
            let [x, z] = interaction::delta(p.position, origin_phase, PHASE_PERIOD);
            let offset = [
                (x / ROOM_SIZE).round() as i32,
                (z / ROOM_SIZE).round() as i32,
            ];
            let key = (
                origin.0.wrapping_add(offset[0]),
                origin.1.wrapping_add(offset[1]),
            );
            let Some(room) = rooms.get(&key) else {
                continue;
            };
            let local = [
                x - offset[0] as f32 * ROOM_SIZE,
                z - offset[1] as f32 * ROOM_SIZE,
            ];
            let Some((ground, _)) = room.terrain.surface(local[0], local[1]) else {
                continue;
            };
            let level = room.living.field.at(game_sim::mobpit::living::uv(local));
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
            for value in [
                x, y, -z, p.alpha, vx, vy, -vz, kind, p.radius, length, p.age, 0.,
            ] {
                self.bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let count = (self.bytes.len() / RECORD_BYTES) as u32;
        if count > 0 {
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.visible = count > 0;
        node.instance_count = Some(count);
        Ok(())
    }
}
