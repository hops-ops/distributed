//! An advected front and a bounded, camera-facing volume for the rotating
//! condensation column. The volume is integrated on the GPU; its debris
//! follows the native AllWeatherJS vortex solver in absolute world metres.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;
use distributed_game_world::weather::{
    storm::Strike,
    vortex::{column, debris_at_state, VortexState},
};

const WIDTH: u32 = 192;
const HEIGHT: u32 = 224;
const DEBRIS: u32 = 360;
use crate::storm_contact::{self, ContactGrid};
const VECTORS: usize = 14 + storm_contact::PACKED;

#[derive(Clone, Copy, Debug)]
pub(crate) struct StormFrame {
    pub front: [f64; 2],
    pub heading: [f64; 2],
    pub width: f32,
    pub strength: f32,
    pub rain: f32,
    pub wind: f32,
    pub tornado: Option<VortexState>,
    pub tornado_seed: u32,
    pub contact: Option<ContactGrid>,
    pub strike: Option<Strike>,
    pub strike_ground_y: f64,
    pub elapsed: f64,
    pub live_temperature: bool,
}

impl StormFrame {
    pub fn rain_at(&self, position: [f64; 2]) -> f32 {
        distributed_game_world::ecology::rain_at(
            self.rain,
            self.front,
            self.heading,
            self.width,
            position,
        )
    }

    pub fn proximity(&self, position: [f64; 2]) -> f64 {
        let across = (position[0] - self.front[0]) * self.heading[0]
            + (position[1] - self.front[1]) * self.heading[1];
        let t = (1. - across.abs() / (f64::from(self.width).max(1.) * 2.4)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
}

struct Plane {
    center: Vector3,
    right: Vector3,
    up: Vector3,
}

/// Project the entire volume bound into the visible camera rectangle. In
/// close passages the near plane may cut the storm; integrate only the
/// visible directions and begin at the eye rather than behind the bound.
fn plane(
    eye: Vector3,
    rotation: Quaternion,
    fov: f64,
    aspect: f64,
    center: Vector3,
    half: Vector3,
) -> Option<Plane> {
    let right = rotation * Vector3::X;
    let up = rotation * Vector3::Y;
    let forward = rotation * -Vector3::Z;
    let limit_y = (fov.to_radians() * 0.5).tan();
    let limit_x = limit_y * aspect;
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut clips_near = false;
    let mut far = 0_f64;
    let mut near = f64::INFINITY;
    for x in [-1., 1.] {
        for y in [-1., 1.] {
            for z in [-1., 1.] {
                let point = center + half * Vector3::new(x, y, z) - eye;
                let depth = point.dot(forward);
                near = near.min(depth);
                far = far.max(depth);
                if depth <= 0.6 {
                    clips_near = true;
                    continue;
                }
                let q = [point.dot(right) / depth, point.dot(up) / depth];
                for i in 0..2 {
                    low[i] = low[i].min(q[i]);
                    high[i] = high[i].max(q[i]);
                }
            }
        }
    }
    if far <= 0.6 {
        return None;
    }
    if clips_near {
        low = [-limit_x, -limit_y];
        high = [limit_x, limit_y];
    } else {
        low[0] = low[0].max(-limit_x);
        low[1] = low[1].max(-limit_y);
        high[0] = high[0].min(limit_x);
        high[1] = high[1].min(limit_y);
    }
    if high[0] <= low[0] || high[1] <= low[1] {
        return None;
    }
    let depth = if clips_near { 1.2 } else { (near + far) * 0.5 };
    Some(Plane {
        center: eye
            + depth * (forward + right * (low[0] + high[0]) * 0.5 + up * (low[1] + high[1]) * 0.5),
        right: right * (high[0] - low[0]) * depth * 0.5,
        up: up * (high[1] - low[1]) * depth * 0.5,
    })
}

pub(super) struct Tornado {
    volume: Object3D,
    debris: Object3D,
    frame: GpuBuffer,
    pieces: GpuBuffer,
    compute: ComputeKernel,
    bytes: Vec<u8>,
}

fn bytes(values: &[[f32; 4]; VECTORS]) -> [u8; VECTORS * 16] {
    let mut bytes = [0; VECTORS * 16];
    for (value, dst) in values.iter().flatten().zip(bytes.as_chunks_mut::<4>().0) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// Screen-space depth varies greatly between the dust, funnel and hollow
/// centre. A coarse regular grid projects the marched mean depth into the
/// real scene depth test while keeping the colour coordinates on one plane.
fn volume_grid() -> Result<BufferGeometry, String> {
    const X: u32 = 48;
    const Y: u32 = 56;
    let mut uv = Vec::with_capacity(((X + 1) * (Y + 1) * 2) as usize);
    let mut indices = Vec::with_capacity((X * Y * 6) as usize);
    for y in 0..=Y {
        for x in 0..=X {
            uv.extend([x as f32 / X as f32 * 2. - 1., y as f32 / Y as f32]);
            if x < X && y < Y {
                let a = y * (X + 1) + x;
                let b = a + X + 1;
                indices.extend([a, a + 1, b + 1, a, b + 1, b]);
            }
        }
    }
    let mut geometry = BufferGeometry::default();
    geometry.set_attribute(
        "position",
        Attribute::F32(
            BufferAttribute::new(vec![0.; ((X + 1) * (Y + 1) * 3) as usize], 3, false)
                .map_err(|e| e.to_string())?,
        ),
    );
    geometry.set_attribute(
        "uv",
        Attribute::F32(BufferAttribute::new(uv, 2, false).map_err(|e| e.to_string())?),
    );
    geometry.set_index(Some(indices));
    Ok(geometry)
}

async fn batch(
    gpu: &mut GpuApp,
    source: &str,
    buffers: &[&GpuBuffer],
    capacity: u32,
    order: i32,
) -> Result<Object3D, String> {
    let shader = if capacity == 1 {
        ShaderProgram::with_projection(
            gpu.renderer(),
            source,
            buffers,
            &[],
            include_str!("vortex-project.wgsl"),
        )
        .await
    } else {
        ShaderProgram::new(gpu.renderer(), source, buffers).await
    }
    .map_err(|e| e.to_string())?;
    let mut mat = MeshBasicMaterial::default();
    let p = &mut mat.properties;
    p.transparent = true;
    p.depth_write = false;
    p.force_single_pass = true;
    p.side = Side::Double;
    p.fog = false;
    p.vertex_program = Some(Arc::new(shader));
    let mesh = if capacity == 1 {
        volume_grid()?
    } else {
        let mut mesh = cards([[0., 0., 0.]])?;
        mesh.instance_count = Some(capacity);
        mesh
    };
    let root = gpu.insert_group();
    let node = gpu
        .spawn_with_material(
            root,
            Arc::new(mesh),
            Arc::new(Material::Basic(mat)),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.frustum_culled = false;
    item.visible = false;
    item.render_order = order;
    Ok(node)
}

impl Tornado {
    pub async fn new(gpu: &mut GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let frame = GpuBuffer::zeroed(renderer, (VECTORS * 16) as u64, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let output = GpuBuffer::zeroed(
            renderer,
            u64::from(WIDTH * HEIGHT * 8),
            BufferAccess::ReadWrite,
        )
        .map_err(|e| e.to_string())?;
        let noise = renderer
            .upload_texture(&Arc::new(clouds::atlas()?))
            .map_err(|e| e.to_string())?;
        let source = format!(
            "{}\n{}",
            include_str!("vortex-frame.wgsl"),
            include_str!("vortex-march.wgsl")
        );
        let compute = ComputeKernel::with_sampled_textures(
            renderer,
            &source,
            &[&frame, &output],
            &[(&noise.view, &noise.sampler)],
        )
        .await
        .map_err(|e| e.to_string())?;
        let pixels = GpuBuffer {
            access: BufferAccess::Read,
            buffer: output.buffer.clone(),
        };
        let source = format!(
            "{}\n{}\n{}",
            include_str!("../climate.wgsl"),
            include_str!("vortex-frame.wgsl"),
            include_str!("vortex-draw.wgsl")
        );
        let volume = batch(gpu, &source, &[climate, &frame, &pixels], 1, 7).await?;
        let pieces = GpuBuffer::zeroed(gpu.renderer(), u64::from(DEBRIS * 32), BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let source = format!(
            "{}\n{}",
            include_str!("../climate.wgsl"),
            include_str!("vortex-debris.wgsl")
        );
        let debris = batch(gpu, &source, &[climate, &pieces], DEBRIS, 8).await?;
        Ok(Self {
            volume,
            debris,
            frame,
            pieces,
            compute,
            bytes: Vec::with_capacity(DEBRIS as usize * 32),
        })
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        storm: Option<&StormFrame>,
        origin: Vector3,
        cycle: &atmosphere::SkyCycle,
    ) -> Result<(), String> {
        let Some((state, seed, contact)) = storm
            .and_then(|s| Some((s.tornado?, s.tornado_seed, s.contact?)))
            .filter(|(s, _, _)| s.wind > 8. && s.radius > 0. && s.cloud_base > s.ground_y)
        else {
            return self.hide(gpu);
        };
        let camera = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?;
        let eye = camera.position;
        let horizontal = Vector3::new(
            state.center.x - origin.x,
            state.ground_y,
            state.center.y - origin.z,
        );
        let distance = (eye - horizontal).length();
        // The bounds include the wall cloud and the ground skirt. Beyond
        // the nearby rooms the storm is already represented in the panorama.
        let fade = (1. - (distance - 260.) / 280.).clamp(0., 1.);
        if fade <= 0. {
            return self.hide(gpu);
        }
        let span = state.cloud_base - state.ground_y;
        let radius = state.radius * 6.6 + state.sway + state.lean.length();
        let center = horizontal + Vector3::Y * span * 0.56;
        let half = Vector3::new(radius, span * 0.66, radius);
        let NodeKind::Camera(Camera::Perspective(cam)) = &camera.kind else {
            return self.hide(gpu);
        };
        let Some(plane) = plane(eye, camera.quaternion, cam.fov, cam.aspect, center, half) else {
            return self.hide(gpu);
        };
        let s = cycle.sun;
        let stroke = cycle.weather.stroke;
        let flash = stroke.source.cloud - origin;
        let (motion, swirl, wide) = storm_contact::motion(seed, state.time, state.phase);
        let (surface, ground) = contact.packed();
        let mut values = [[0.; 4]; VECTORS];
        values[..12].copy_from_slice(&[
            horizontal.extend(f64::from(swirl)).as_vec4().to_array(),
            [
                state.wind as f32,
                state.radius as f32,
                state.moisture as f32,
                state.dust as f32,
            ],
            [
                state.lean.x as f32,
                state.lean.y as f32,
                state.sway as f32,
                wide,
            ],
            [
                state.cloud_base as f32,
                radius as f32,
                fade as f32,
                state.tip as f32,
            ],
            eye.extend(0.).as_vec4().to_array(),
            plane.center.extend(0.).as_vec4().to_array(),
            plane.right.extend(0.).as_vec4().to_array(),
            plane.up.extend(0.).as_vec4().to_array(),
            s.sun.extend(s.sunlight).as_vec4().to_array(),
            cycle.haze().0.extend(s.ambient).as_vec4().to_array(),
            flash.extend(stroke.charge).as_vec4().to_array(),
            [
                s.daylight as f32,
                s.night as f32,
                s.sunset as f32,
                cycle.weather.conditions.rain as f32,
            ],
        ]);
        values[12] = motion;
        values[13] = surface;
        values[14..].copy_from_slice(&ground);
        self.frame
            .write(gpu.renderer(), 0, &bytes(&values))
            .map_err(|e| e.to_string())?;
        self.compute
            .dispatch(gpu.renderer(), [WIDTH / 8, HEIGHT / 8, 1])
            .map_err(|e| e.to_string())?;
        gpu.scene_mut()
            .get_mut(self.volume)
            .map_err(|e| e.to_string())?
            .visible = true;
        self.debris(gpu, &state, seed, &contact, origin, eye, fade)
    }

    fn debris(
        &mut self,
        gpu: &mut GpuApp,
        state: &VortexState,
        seed: u32,
        ground: &ContactGrid,
        origin: Vector3,
        eye: Vector3,
        fade: f64,
    ) -> Result<(), String> {
        self.bytes.clear();
        if state.dust > 0.02 {
            let world_eye = eye + origin;
            for index in 0..DEBRIS {
                let Some(p) = debris_at_state(seed, index, state) else {
                    continue;
                };
                let contact = ground.at([p.position.x, p.position.z]);
                let clearance = p.position.y - f64::from(contact.height);
                if clearance < 0.025 {
                    continue;
                }
                let spray = contact.water > 0.5;
                let c = column(state, p.height);
                let delta = p.position - Vector3::new(c.center.x, p.position.y, c.center.y);
                let direction =
                    Vector3::new(c.center.x - world_eye.x, 0., c.center.y - world_eye.z)
                        .normalize_or_zero();
                if delta.dot(direction) > 0. && delta.cross(direction).length() < c.funnel * 0.85 {
                    continue;
                }
                let pos = p.position - origin;
                let size = (0.035 + p.size * p.size * 0.28 + p.heavy * 0.045)
                    * if spray { 0.58 } else { 1. };
                for value in [
                    pos.x,
                    pos.y,
                    pos.z,
                    fade * p.appear * (clearance / 0.24).min(1.) * if spray { 0.77 } else { 1. },
                    size,
                    p.spin_a,
                    p.spin_b,
                    p.pick + if spray { 1. } else { 0. },
                ] {
                    self.bytes.extend_from_slice(&(value as f32).to_le_bytes());
                }
            }
        }
        let count = (self.bytes.len() / 32) as u32;
        if count > 0 {
            self.pieces
                .write(gpu.renderer(), 0, &self.bytes)
                .map_err(|e| e.to_string())?;
        }
        let item = gpu
            .scene_mut()
            .get_mut(self.debris)
            .map_err(|e| e.to_string())?;
        item.visible = count > 0;
        item.instance_count = Some(count);
        Ok(())
    }

    fn hide(&self, gpu: &mut GpuApp) -> Result<(), String> {
        for node in [self.volume, self.debris] {
            gpu.scene_mut()
                .get_mut(node)
                .map_err(|e| e.to_string())?
                .visible = false;
        }
        Ok(())
    }
}
