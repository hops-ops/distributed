//! The narrow reaction zone along the fuel bed is independent of the budget
//! for ray-marched smoke columns. Each flame has a fixed root on the terrain.
use super::*;
use distributed_game_world::combustion::fireline::{offset, Patch, SAMPLES};

// At most one root per square metre within a 48 m disc, including the rim.
const CAPACITY: usize = 8192;
const HEADER: usize = 16;
const BYTES: usize = 32;

struct Flame {
    distance: f32,
    data: [f32; 8],
}

pub(super) struct FireBed {
    node: Object3D,
    buffer: GpuBuffer,
    flames: Vec<Flame>,
    bytes: Vec<u8>,
}

fn ribbon() -> Result<BufferGeometry, String> {
    let mut xyz = Vec::new();
    let mut uv = Vec::new();
    let mut indices = Vec::new();
    for (row, t) in [0., 0.16, 0.38, 0.65, 1.].into_iter().enumerate() {
        for side in [-1., 1.] {
            xyz.extend([side, t, 0.]);
            uv.extend([side, t]);
        }
        if row > 0 {
            let j = (row * 2) as u32;
            indices.extend([j - 2, j - 1, j, j, j - 1, j + 1]);
        }
    }
    let mut geometry = mesh_from(xyz, uv, indices)?;
    geometry.instance_count = Some(CAPACITY as u32);
    Ok(geometry)
}

impl FireBed {
    pub(super) async fn new(gpu: &mut GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let buffer = GpuBuffer::zeroed(
            gpu.renderer(),
            (HEADER + CAPACITY * BYTES) as u64,
            BufferAccess::Read,
        )
        .map_err(|e| e.to_string())?;
        let source = concat!(
            include_str!("../climate.wgsl"),
            "\n",
            include_str!("front.wgsl")
        );
        let shader = ShaderProgram::new(gpu.renderer(), source, &[climate, &buffer])
            .await
            .map_err(|e| e.to_string())?;
        let mut material = MeshBasicMaterial::default();
        let p = &mut material.properties;
        p.transparent = true;
        p.depth_write = false;
        p.force_single_pass = true;
        p.side = Side::Double;
        p.fog = true;
        p.vertex_program = Some(Arc::new(shader));
        let root = gpu.insert_group();
        let node = gpu
            .spawn_with_material(
                root,
                Arc::new(ribbon()?),
                Arc::new(Material::Basic(material)),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let batch = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        batch.name = "Grass fire front".into();
        batch.frustum_culled = false;
        batch.visible = false;
        batch.instance_count = Some(0);
        batch.render_order = 7;
        Ok(Self {
            node,
            buffer,
            flames: Vec::new(),
            bytes: Vec::new(),
        })
    }

    pub(super) fn gather(&mut self, cell: &Burn, patch: &Patch, eye: Vector3) {
        let [x, y] = scorch::corner(cell.key);
        for i in 0..SAMPLES {
            let Scar { heat, char } = patch.sample(i);
            if heat < 0.17 {
                continue;
            }
            let [u, v] = offset(i);
            let foot = cell.origin
                + Vector3::new(f64::from(x + u), patch.bed[i].into(), -f64::from(y + v));
            let distance = foot.distance(eye) as f32;
            if distance >= 48. {
                continue;
            }
            let seed = grid::unit(grid::hash32(cell.id ^ (i as u32).wrapping_mul(0x9e37_79b9)));
            self.flames.push(Flame {
                distance,
                data: [
                    foot.x as f32,
                    foot.y as f32,
                    foot.z as f32,
                    seed,
                    heat,
                    char,
                    cell.flow[0],
                    cell.flow[1],
                ],
            });
        }
    }

    pub(super) fn draw(&mut self, gpu: &mut GpuApp, time: f32) -> Result<(), String> {
        let count = self.flames.len();
        debug_assert!(count <= CAPACITY);
        if count != 0 {
            // Back to front in one instanced draw. The secondary key keeps
            // the order deterministic when roots are equidistant.
            self.flames.sort_unstable_by(|a, b| {
                b.distance
                    .total_cmp(&a.distance)
                    .then(a.data[3].total_cmp(&b.data[3]))
            });
            self.bytes.clear();
            self.bytes.reserve(HEADER + count * BYTES);
            self.bytes.extend_from_slice(&time.to_le_bytes());
            self.bytes.resize(HEADER, 0);
            for f in self.flames.drain(..).take(CAPACITY) {
                for value in f.data {
                    self.bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
            self.buffer
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        let batch = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        batch.instance_count = Some(count.min(CAPACITY) as u32);
        batch.visible = count > 0;
        Ok(())
    }
}
