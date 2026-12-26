//! The narrow reaction zone along the fuel bed is independent of the budget
//! for ray-marched smoke columns. Each flame has a fixed root on the terrain.
use super::*;
use distributed_game_world::combustion::fireline::{offset, Patch, SAMPLES};

// At most one root per square metre within a 48 m disc, including the rim.
const CAPACITY: usize = 8192;
const HEADER: usize = 16;
const BYTES: usize = 48;

struct Flame {
    distance: f32,
    data: [f32; 12],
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
    // Resolve the curl between the root and tip. A handful of long
    // segments leave sharp elbows when viewed along the wind.
    const SEGMENTS: u32 = 10;
    for row in 0..=SEGMENTS {
        let t = row as f32 / SEGMENTS as f32;
        for side in [-1., 1.] {
            xyz.extend([side, t, 0.]);
            uv.extend([side, t]);
        }
        if row > 0 {
            let j = row * 2;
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

    pub(super) fn gather(
        &mut self,
        cell: &Burn,
        patch: &Patch,
        eye: Vector3,
        ground: Option<(&RoomTerrain, distributed_game_world::ecology::WaterField)>,
        [trunk_roots, wet_roots]: [u16; 2],
    ) {
        let [x, y] = scorch::corner(cell.key);
        for i in 0..SAMPLES {
            if wet_roots & (1 << i) != 0 {
                continue;
            }
            let Scar { heat, char } = patch.sample(i);
            let rich = patch.emission(i);
            let basal_litter = trunk_roots & (1 << i) != 0;
            let rising = rich.map_or(heat, |s| s.release * if basal_litter { 0.24 } else { 1. });
            if rich.map_or(rising < 0.17, |_| rising < 0.0025) {
                continue;
            }
            let [u, v] = offset(i);
            let key = grid::hash32(cell.id ^ (i as u32).wrapping_mul(0x9e37_79b9));
            let seed = grid::unit(key);
            let mut point = [x + u, y + v];
            let mut height = patch.bed[i];
            if let Some((terrain, water)) = ground {
                let jitter = |salt| grid::unit(grid::hash32(key ^ salt)) - 0.5;
                // The whole support square is surveyed. Keep variation inside
                // that square and take the height at the actual tuft.
                let shifted = [
                    point[0] + jitter(0x90ef) * 0.66,
                    point[1] + jitter(0xd824) * 0.66,
                ];
                if let Some((altitude, _)) = terrain
                    .surface(shifted[0], shifted[1])
                    .filter(|(_, slope)| slope[0].hypot(slope[1]) < 1.2)
                {
                    if altitude > water.at(living::uv(shifted)) + 0.025 {
                        point = shifted;
                        height = altitude;
                    }
                }
            }
            let foot = cell.origin
                + Vector3::new(f64::from(point[0]), height.into(), -f64::from(point[1]));
            let distance = foot.distance(eye) as f32;
            if distance >= 48. {
                continue;
            }
            let [east, north] = [
                cell.key[0] as f64 * 4. + f64::from(u),
                cell.key[1] as f64 * 4. + f64::from(v),
            ];
            let phase = |x: f64| x.rem_euclid(std::f64::consts::TAU) as f32;
            let [wx, wy] = patch.wind();
            self.flames.push(Flame {
                distance,
                data: [
                    foot.x as f32,
                    foot.y as f32,
                    foot.z as f32,
                    seed,
                    rising,
                    char,
                    wx,
                    -wy,
                    rich.map_or(0., |s| if s.wood { 2. } else { 1. }),
                    phase(0.23 * east + 0.31 * north),
                    phase(-0.48 * east + 0.34 * north),
                    grid::unit(grid::hash32(key ^ 0xa8cf_de73)),
                ],
            });
        }
    }

    pub(super) fn draw(&mut self, gpu: &mut GpuApp, time: f32) -> Result<[usize; 2], String> {
        let clipped = self.flames.len().saturating_sub(CAPACITY);
        let order = |a: &Flame, b: &Flame| {
            b.distance
                .total_cmp(&a.distance)
                .then(a.data[3].total_cmp(&b.data[3]))
        };
        if clipped > 0 {
            self.flames.select_nth_unstable_by(clipped, order);
            self.flames.drain(..clipped);
        }
        let count = self.flames.len();
        if count != 0 {
            // Back to front in one instanced draw. The secondary key keeps
            // the order deterministic when roots are equidistant.
            self.flames.sort_unstable_by(order);
            self.bytes.clear();
            self.bytes.reserve(HEADER + count * BYTES);
            self.bytes.extend_from_slice(&time.to_le_bytes());
            self.bytes.resize(HEADER, 0);
            for f in self.flames.drain(..) {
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
        batch.instance_count = Some(count as u32);
        batch.visible = count > 0;
        Ok([count, clipped])
    }
}
