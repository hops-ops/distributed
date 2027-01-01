//! A single indexed mesh per bird, shared by all nearby owners. The bird
//! lives under the body root, independent of equipment and first-person hide.
use super::companion_cues::{Cue, Ribbons, Signal};
use super::*;
use crate::raptor::{flight, talons};
use distributed_game_three::three_rs_wasm::{
    material::MeshStandardMaterial, shadow::ShadowProgram,
};

pub(super) struct Flock {
    pub(super) material: Arc<Material>,
    guards: [Arc<BufferGeometry>; 2],
}

pub(super) struct Bird {
    node: Object3D,
    guard: Object3D,
    kind: u8,
    detail: bool,
    flight: flight::Flight,
    cue: Option<Cue>,
    bob: f64,
}

pub(super) struct Frame<'a> {
    pub models: &'a mut companion_models::Models,
    pub eye: Vector3,
    pub owner: Vector3,
    pub dt: f64,
    pub reduced: bool,
}

fn step(e: &Drawn, frame: Frame<'_>, socket: Option<(Vector3, f64)>) -> flight::Frame {
    let speed = f64::from(e.vx.hypot(e.vy));
    let still = speed < 0.12
        && !e.airborne
        && e.travel & game_sim::mobpit::living::MODE == 0
        && e.swing == 0
        && e.shot == 0
        && e.defense == 0;
    flight::Frame {
        owner: frame.owner,
        face: f64::from(e.face),
        speed,
        still,
        socket,
        state: e.pet_status as u8,
        target: e.pet_offset,
        level: e.pet_level,
        portrait: e.portrait(),
        reduced: frame.reduced,
        dt: frame.dt,
    }
}

fn signal(action: u8, sample: &flight::Pose, reduced: bool) -> Option<Signal> {
    let progress = sample.uniforms[2][3];
    if action == game_sim::mobpit::companion::MEND {
        return Some(Signal {
            action,
            progress,
            at: sample.position,
            reduced,
            ..Signal::default()
        });
    }
    if reduced {
        return None;
    }
    let (at, heading) = sample.contact?;
    Some(Signal {
        action,
        at,
        heading,
        progress: 2. * progress - 1.,
        ..Signal::default()
    })
}

impl Flock {
    pub async fn new(
        gpu: &GpuApp,
        climate: Option<&super::local_lights::Bindings<'_>>,
    ) -> Result<Self, String> {
        let surface = [&super::around(climate), include_str!("raptor-surface.wgsl")].join("\n");
        let output = include_str!("raptor-output.wgsl");
        let (surface, output) = if climate.is_some() {
            (
                super::graphics::guide_surface(&surface),
                super::graphics::guide_output(output),
            )
        } else {
            (surface, output.to_string())
        };
        let color = ShaderProgram::with_surface(
            gpu.renderer(),
            &[
                include_str!("sunlight.wgsl"),
                include_str!("charm.wgsl"),
                include_str!("raptor.wgsl"),
                distributed_game_three::gpu::SHADOW_PAYLOAD_WGSL,
                include_str!("fibre.wgsl"),
                include_str!("charm-color.wgsl"),
                include_str!("raptor-feather.wgsl"),
                include_str!("raptor-color.wgsl"),
            ]
            .join("\n"),
            &surface,
            &output,
            climate.map_or(&[], |inputs| inputs.as_slice()),
            &[],
        )
        .await
        .map_err(|e| e.to_string())?;
        let mut mat = MeshStandardMaterial::default();
        mat.properties.fog = climate.is_none();
        mat.properties.vertex_program = Some(Arc::new(color));
        mat.properties.side = Side::Double;
        if climate.is_some() {
            let shadow = ShadowProgram::new(
                gpu.renderer(),
                concat!(
                    include_str!("charm.wgsl"),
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
            guards: [
                companion_models::plumage(talons::guard(false))?,
                companion_models::plumage(talons::guard(true))?,
            ],
        })
    }

    pub fn sync(
        &mut self,
        gpu: &mut GpuApp,
        ribbons: &Ribbons,
        body: &mut Body,
        e: &Drawn,
        frame: Option<Frame<'_>>,
        indoors: impl Fn(Vector3) -> bool,
    ) -> Result<(), String> {
        let kind = if frame.is_some() { e.companion() } else { 0 };
        if body.bird.as_ref().is_some_and(|bird| bird.kind != kind) {
            if let Some(old) = body.bird.take() {
                if let Some(cue) = old.cue {
                    gpu.dispose(cue.node).map_err(|e| e.to_string())?;
                }
                gpu.dispose(old.guard).map_err(|e| e.to_string())?;
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
        }
        let Some(frame) = frame.filter(|_| (1..=2).contains(&kind)) else {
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
        let detail = e.portrait() || frame.eye.distance(at) < if was_close { 8.4 } else { 6.95 };
        let (shape, detail) = frame.models.select(kind, detail)?;
        let leather = &self.guards[usize::from(detail)];
        if let Some(bird) = &mut body.bird {
            if detail != bird.detail {
                for (id, geometry) in [(bird.node, &shape), (bird.guard, leather)] {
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
                    shape,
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
            let seed = e.k.bytes().fold(0u8, u8::wrapping_add);
            body.bird = Some(Bird {
                node,
                guard,
                kind,
                detail,
                cue: None,
                flight: flight::Flight::new(kind, f64::from(e.face), seed),
                bob: 0.,
            });
        }
        if let Some(bird) = &mut body.bird {
            let socket = match body.avatar.as_mut().filter(|a| a.visible) {
                Some(avatar) => avatar.perch(gpu.scene(), body.root)?,
                None => None,
            };
            let reduced = frame.reduced;
            let grip = socket.map(|p| (p.point, p.yaw));
            let mut sample = bird.flight.sample(step(e, frame, grip), indoors);
            sample.uniforms[3][3] += crate::charm::packed(e.pet_charm);
            ribbons.sync(
                gpu,
                body.root,
                &mut bird.cue,
                e,
                signal((e.pet_status as u8) >> 5, &sample, reduced),
            )?;
            bird.bob = sample.bob;
            let guard = gpu
                .scene_mut()
                .get_mut(bird.guard)
                .map_err(|e| e.to_string())?;
            guard.visible = socket.is_some();
            if let Some(pad) = socket {
                guard.position = pad.point;
                guard.quaternion = Quaternion::from_rotation_y(pad.yaw);
                guard.scale = Vector3::splat(talons::SCALE);
                guard.cast_shadow = true;
                guard.receive_shadow = true;
                guard.matrix_world_needs_update = true;
                if let NodeKind::Mesh(m) = &mut guard.kind {
                    let mut pose = crate::pose::Uniforms::default();
                    pose[0][0] = (pad.extension / talons::SCALE) as f32;
                    pose[0][1] = pad.lining;
                    pose[3][2] = bird.flight.perched() as f32;
                    pose[4][1] = f32::from(e.portrait());
                    apply_pose(m, &pose);
                }
            }
            let node = gpu
                .scene_mut()
                .get_mut(bird.node)
                .map_err(|e| e.to_string())?;
            node.position = sample.position;
            node.quaternion = sample.rotation;
            node.scale = Vector3::splat(talons::SCALE);
            node.cast_shadow = true;
            node.receive_shadow = true;
            node.matrix_world_needs_update = true;
            if let NodeKind::Mesh(m) = &mut node.kind {
                apply_pose(m, &sample.uniforms);
            }
        }
        Ok(())
    }
}

impl Bird {
    pub fn portrait(&self, gpu: &GpuApp, at: Vector3) -> Result<Portrait, String> {
        // Sample the same transformation as the wing root, including
        // the dive, bank and handoff to the animated shoulder socket.
        let node = gpu.scene().get(self.node).map_err(|e| e.to_string())?;
        let point =
            |p| at + node.position - Vector3::Y * self.bob + node.quaternion * (node.scale * p);
        let folded = self.flight.perched();
        Ok(Portrait {
            center: point(Vector3::new(0.015, 0.052, 0.)),
            face: point(Vector3::new(0.233, 0.116, 0.)),
            full: 1.96 - 1.07 * folded,
            close: if self.kind == 2 { 0.44 } else { 0.395 },
        })
    }
}
