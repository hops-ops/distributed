//! A single indexed mesh per bird, shared by all nearby owners. The bird
//! lives under the body root, independent of equipment and first-person hide.
use super::*;
use crate::raptor::{talons, Plumage};
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};

pub(super) struct Flock {
    pub(super) material: Arc<Material>,
    shapes: [Option<Arc<BufferGeometry>>; 4],
    guards: [Arc<BufferGeometry>; 2],
}

pub(super) struct Bird {
    node: Object3D,
    guard: Object3D,
    kind: u8,
    detail: bool,
    heading: f64,
    phase: f64,
    age: f64,
    offset: Vector3,
    rest: f64,
    fold: f64,
}

fn mesh(model: Plumage) -> Result<Arc<BufferGeometry>, String> {
    let mut geometry = mesh_from(model.positions, model.uv, model.indices)?;
    set_colors(&mut geometry, model.colors)?;
    Ok(Arc::new(geometry))
}

impl Flock {
    pub async fn new(gpu: &GpuApp, climate: Option<&GpuBuffer>) -> Result<Self, String> {
        let color = ShaderProgram::with_surface(
            gpu.renderer(),
            concat!(
                include_str!("sunlight.wgsl"),
                "\n",
                include_str!("raptor.wgsl"),
                "\n",
                include_str!("raptor-color.wgsl")
            ),
            &[super::around(climate), include_str!("raptor-surface.wgsl")].join("\n"),
            include_str!("raptor-output.wgsl"),
            climate.as_slice(),
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshStandardMaterial::default();
        mat.properties.vertex_program = Some(Arc::new(color));
        mat.properties.side = Side::Double;
        mat.properties.vertex_colors = true;
        if climate.is_some() {
            let shadow = ShadowProgram::new(
                gpu.renderer(),
                concat!(
                    include_str!("raptor.wgsl"),
                    "\nfn shade(s:VertexOut,c:vec4<f32>)->vec4<f32>{return c;}"
                ),
            )
            .await
            .map_err(|e| e.to_string())?;
            mat.properties.shadow_program = Some(Arc::new(shadow));
        }
        Ok(Self {
            material: Arc::new(Material::Standard(mat)),
            shapes: Default::default(),
            guards: [mesh(talons::guard(false))?, mesh(talons::guard(true))?],
        })
    }

    pub fn sync(
        &mut self,
        gpu: &mut GpuApp,
        body: &mut Body,
        e: &Drawn,
        eye: Option<Vector3>,
        dt: f64,
        indoors: impl Fn(Vector3) -> bool,
    ) -> Result<(), String> {
        let kind = if eye.is_some() { e.companion() } else { 0 };
        if body.bird.as_ref().is_some_and(|bird| bird.kind != kind) {
            if let Some(old) = body.bird.take() {
                gpu.dispose(old.guard).map_err(|e| e.to_string())?;
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
        }
        let Some(eye) = eye.filter(|_| (1..=2).contains(&kind)) else {
            return Ok(());
        };
        // A diving bird can be several metres from the owner. Switch at
        // different distances on approach and departure to avoid flicker.
        let (at, was_close) = if let Some(bird) = &body.bird {
            let node = gpu.scene().get(bird.node).map_err(|e| e.to_string())?;
            (node.position, bird.detail)
        } else {
            (Vector3::Y * 1.8, false)
        };
        let detail = e.portrait() || eye.distance(at) < if was_close { 8.4 } else { 6.95 };
        let slot = &mut self.shapes[usize::from(kind - 1) * 2 + usize::from(detail)];
        if slot.is_none() {
            *slot = Some(mesh(Plumage::build(kind == 2, detail))?);
        }
        let shape = slot.as_ref().ok_or("missing plumage")?;
        let leather = &self.guards[usize::from(detail)];
        if let Some(bird) = &mut body.bird {
            if detail != bird.detail {
                for (id, geometry) in [(bird.node, shape), (bird.guard, leather)] {
                    let node = gpu.scene_mut().get_mut(id).map_err(|e| e.to_string())?;
                    if let NodeKind::Mesh(m) = &mut node.kind {
                        m.geometry = Arc::clone(geometry);
                    }
                }
                bird.detail = detail;
            }
        } else {
            let node = gpu
                .spawn_with_material(
                    body.root,
                    Arc::clone(shape),
                    Arc::clone(&self.material),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let guard = gpu
                .spawn_with_material(
                    body.root,
                    Arc::clone(leather),
                    Arc::clone(&self.material),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let phase = e.k.bytes().fold(0u8, u8::wrapping_add) as f64 * 0.11;
            body.bird = Some(Bird {
                node,
                guard,
                kind,
                detail,
                heading: f64::from(e.face),
                phase,
                age: phase,
                offset: Vector3::ZERO,
                rest: 0.,
                fold: 0.,
            });
        }
        if let Some(bird) = &mut body.bird {
            let socket = body
                .avatar
                .as_ref()
                .filter(|a| a.visible)
                .map(|a| a.perch(gpu.scene_mut(), body.root))
                .transpose()?;
            let guard = gpu
                .scene_mut()
                .get_mut(bird.guard)
                .map_err(|e| e.to_string())?;
            guard.visible = socket.is_some();
            if let Some((at, heading)) = socket {
                guard.position = at;
                guard.quaternion = Quaternion::from_rotation_y(heading);
                guard.scale = Vector3::splat(talons::SCALE);
                guard.cast_shadow = true;
                guard.receive_shadow = true;
                guard.matrix_world_needs_update = true;
                if let NodeKind::Mesh(m) = &mut guard.kind {
                    let mut pose = crate::pose::Uniforms::default();
                    pose[3][2] = bird.perched() as f32;
                    pose[4][1] = f32::from(e.portrait());
                    apply_pose(m, &pose);
                }
            }
            bird.fly(gpu, e, dt.clamp(0., 0.15), socket, indoors)?;
        }
        Ok(())
    }
}

impl Bird {
    fn perched(&self) -> f64 {
        self.fold * self.fold * (3. - 2. * self.fold)
    }

    pub fn portrait(&self, gpu: &GpuApp, at: Vector3) -> Result<Portrait, String> {
        // Sample the same transformation as the wing root, including
        // the dive, bank and handoff to the animated shoulder socket.
        let node = gpu.scene().get(self.node).map_err(|e| e.to_string())?;
        let point = |p| at + node.position + node.quaternion * (node.scale * p);
        let folded = self.perched();
        Ok(Portrait {
            center: point(Vector3::new(0.015, 0.052, 0.)),
            face: point(Vector3::new(0.233, 0.116, 0.)),
            full: 1.96 - 1.07 * folded,
            close: if self.kind == 2 { 0.44 } else { 0.395 },
        })
    }

    fn fly(
        &mut self,
        gpu: &mut GpuApp,
        e: &Drawn,
        dt: f64,
        socket: Option<(Vector3, f64)>,
        indoors: impl Fn(Vector3) -> bool,
    ) -> Result<(), String> {
        let state = e.pet_status as u8;
        let [x, y, z, _] = e.pet_offset.to_le_bytes();
        let action = state >> 5;
        let t = 1. - f64::from(state & 31) / 30.;
        let dive = action == 1 || action == 2;
        let arc = (std::f64::consts::PI * t).sin().powi(2);
        let reach = if dive { arc } else { 0. };
        let speed = f64::from(e.vx.hypot(e.vy));
        let cruise = (speed / 5.).min(1.);
        let owl = self.kind == 2;
        let beat = if owl { 3.15 } else { 3.85 };
        self.phase = (self.phase + dt * std::f64::consts::TAU * (beat - 1.1 * cruise))
            % std::f64::consts::TAU;
        let (s, c) = self.phase.sin_cos();
        // Alternate downstrokes with glides while keeping pace.
        // Dives tuck the wings until the last flare.
        let lift = (self.age * 2.1).sin() + 0.34 * (self.age * 3.13).cos();
        let glide = cruise * (lift + 0.47).clamp(0., 1.);
        let beat_strength = (1. - 0.42 * cruise) * (1. - 0.95 * glide) * (1. - 0.72 * reach);
        let angle = f64::from(e.face);
        let forward = Vector3::new(angle.cos(), 0., -angle.sin());
        let right = Vector3::new(angle.sin(), 0., angle.cos());
        // Hover off the sword side, falling behind as the owner accelerates.
        let drift = (self.age * 1.35).sin();
        let bank = (self.age * 0.73).sin() * (1. - cruise);
        let trail = right * (1.31 + drift * 0.14) - forward * (0.09 + 0.64 * cruise - bank * 0.82)
            + Vector3::new(0., 1.83 + 0.089 * (self.age * 2.2).sin(), 0.);
        // It has no room to fly in a house, nor through its wall.
        let housed = indoors(Vector3::ZERO) || indoors(trail);
        let still = speed < 0.09
            && !e.airborne
            && e.travel & game_sim::mobpit::living::MODE == 0
            && e.swing == 0
            && e.shot == 0
            && e.defense == 0;
        let resting = action == 0 && (housed || socket.is_some() && still);
        self.rest = if resting { self.rest + dt } else { 0. };
        let settles = resting && (housed || self.rest > 3.2);
        self.fold = (self.fold + dt * if settles { 1.09 } else { -4.7 }).clamp(0., 1.);
        let perched = self.perched();
        let ease = 1. - (-5.4 * dt).exp();
        self.offset = if self.offset == Vector3::ZERO {
            trail
        } else {
            self.offset + (trail - self.offset) * ease
        };
        self.age += dt;
        let impact = Vector3::new(x as i8 as f64, z as i8 as f64, -(y as i8 as f64)) * 0.1;
        let dest = impact + Vector3::new(0., 0.2, 0.);
        let path = dest - self.offset;
        let look = if dive && t < 0.57 {
            path
        } else if dive {
            -path
        } else if action == 3 {
            -self.offset
        } else {
            forward - right * (bank * 0.62 * (1. - perched))
        };
        let turn = -look.z.atan2(look.x) - self.heading;
        let delta = turn.sin().atan2(turn.cos());
        self.heading += delta * (1. - (-(if dive { 18. } else { 5. }) * dt).exp());
        let pitch = 0.135 * (1. - cruise) + 0.047 * c
            - 0.57 * (t * std::f64::consts::TAU).sin() * f64::from(dive);
        let pitch = pitch + (talons::PITCH - pitch) * perched;
        let roll = (delta * 0.36).clamp(-0.59, 0.59) * (1. - perched);
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.position = self.offset
            + path * reach
            + Vector3::new(
                0.,
                0.052 * s * beat_strength
                    + if dive {
                        0.46 * (2. * std::f64::consts::PI * t).sin().powi(2)
                    } else {
                        arc * 0.38
                    },
                0.,
            );
        // The toes come forward as the breast pitches up. Align them
        // with the animated shoulder when the wings are fully tucked.
        // In first person nobody sees the own shoulder.
        let shoulder = right * 0.24 - forward * 0.12 + Vector3::new(0., 1.42, 0.);
        let (point, yaw) = socket.unwrap_or((shoulder, angle));
        let correction = yaw - self.heading;
        let heading = self.heading + correction.sin().atan2(correction.cos()) * perched;
        let pad = talons::perched_root(point, yaw);
        node.position += (pad - node.position) * perched
            + Vector3::new(0., 0.23 * (std::f64::consts::PI * perched).sin(), 0.);
        node.scale = Vector3::splat(talons::SCALE);
        node.quaternion = Quaternion::from_rotation_y(heading)
            * Quaternion::from_rotation_z(pitch)
            * Quaternion::from_rotation_x(roll);
        node.cast_shadow = true;
        node.receive_shadow = true;
        node.matrix_world_needs_update = true;
        let mut pose = crate::pose::Uniforms::default();
        pose[0] = [
            0.16 + 0.79 * s * beat_strength,
            -0.58 * c * beat_strength - 0.16,
            0.19 * c.max(0.) + 0.44 * reach,
            -0.53 * c * beat_strength,
        ]
        .map(|v| v as f32);
        // Short glances separated by holds. The head levels out and
        // fixes on the target as soon as a strike begins.
        let scan = (self.age * 1.39).sin() + 0.56 * (self.age * 2.42).cos();
        let glance = (2.1 * scan).tanh() * (1. - 0.72 * cruise) * f64::from(!dive);
        pose[1] = [
            0.12 + 0.13 * c * (1. - perched),
            (0.66 - 0.23 * cruise + 0.28 * reach) * (1. - perched) + 0.245 * perched,
            (-1.25 + 2.13 * reach) * (1. - perched),
            (if owl { 0.98 } else { 0.47 }) * glance,
        ]
        .map(|v| v as f32);
        let glow = match action {
            2 => [1., 0.31, 0.038],
            3 => [0.08, 0.94, 0.73],
            _ => [0.; 3],
        };
        pose[2] = [
            glow[0] * arc as f32,
            glow[1] * arc as f32,
            glow[2] * arc as f32,
            t as f32,
        ];
        pose[3] = [
            pitch as f32,
            f32::from(owl),
            perched as f32,
            f32::from(e.pet_level),
        ];
        let interval = if owl { 4.77 } else { 3.62 };
        let blink = (1. - ((self.age % interval) - 0.14).abs() / 0.112).max(0.);
        pose[4] = [
            (blink * f64::from(!dive)) as f32,
            f32::from(e.portrait()),
            ((1. - perched) * (1. - reach)) as f32,
            0.,
        ];
        let [gx, gy, gz] = talons::GRIP;
        pose[5] = [gx, gy, gz, talons::PITCH as f32];
        if let NodeKind::Mesh(m) = &mut node.kind {
            apply_pose(m, &pose);
        }
        Ok(())
    }
}
