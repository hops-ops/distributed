//! Local combat practice on an isolated stage. No room session, input
//! forwarding, rewards or attack commands are created by this page.
use super::{
    avatar, mesh_from, Arc, Camera, CanvasOutput, Color, GpuApp, HtmlCanvasElement, JsValue, Light,
    Material, Mesh, MeshBasicMaterial, NodeKind, Object3D, RendererConfig, Side, Vector3,
};
use crate::sparring::{Bank, Director};
use distributed_game_three::{LightingConfig, Vec3};
use game_sim::mobpit::fight::{landing_turn, released_knockdown};
use game_sim::mobpit::sparring::{
    self as rules, Action, Bout, Mode, BRIDGE_END, BRIDGE_OPEN, GRIP_END, REVERSE_END, REVERSE_OPEN,
};
use wasm_bindgen::prelude::wasm_bindgen;

fn js(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
pub struct OpenMat {
    gpu: GpuApp,
    fighters: [avatar::Avatar; 2],
    stage: Object3D,
    motions: Bank,
    director: Director,
    bout: Bout,
    swap: bool,
    focus: f64,
    distance: f64,
}

impl OpenMat {
    pub(super) async fn mount(
        canvas: HtmlCanvasElement,
        library: &avatar::Models,
        bytes: Vec<u8>,
        software: bool,
    ) -> Result<Self, JsValue> {
        let motions = Bank::parse(bytes).map_err(js)?;
        let config = RendererConfig {
            fov: 32.,
            samples: if software { 1 } else { 4 },
            srgb: false,
            near: 0.05,
            far: 52.,
            lighting: LightingConfig {
                sky: 0xc1e1ff,
                ground: 0xb79780,
                hemi_intensity: 1.56,
                sun_color: 0xffe5cb,
                sun_intensity: 2.68,
                sun_position: Vec3::new(-2.8, 5., 3.5),
                sun_target: Vec3::new(0., 0.95, 0.),
            },
            ..RendererConfig::default()
        };
        let mut gpu = GpuApp::mount(canvas, config).await.map_err(js)?;
        let mut programs =
            avatar::Programs::new(&gpu, false, false, &super::around(None), &[], None)
                .await
                .map_err(js)?;
        if software {
            programs.standard();
        }
        let floor = gpu
            .compile_output_shader(include_str!("sparring.wgsl"))
            .await
            .map_err(js)?;
        let scene = gpu.scene_mut();
        let rim = scene.insert(NodeKind::Light(Light::Directional {
            color: Color::from_hex(0x9cd9fc),
            intensity: 3.85,
            target: Vector3::Y,
        }));
        scene.get_mut(rim).map_err(js)?.position = Vector3::new(1.8, 2.7, -3.);
        let geometry = mesh_from(
            vec![
                -24., 0., 14., 24., 0., 14., 24., 0., -6., -24., 0., -6., -24., 0., -6., 24., 0.,
                -6., 24., 17., -6., -24., 17., -6.,
            ],
            vec![0.; 16],
            vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
        )
        .map_err(js)?;
        let mut paint = MeshBasicMaterial::default();
        paint.properties.side = Side::Double;
        paint.properties.vertex_program = Some(Arc::new(floor));
        let stage = scene.insert(NodeKind::Mesh(Mesh::new(
            Arc::new(geometry),
            Arc::new(Material::Basic(paint)),
        )));
        let root = scene.insert(NodeKind::Group);
        let mut actor = |i| library.spawn(scene, root, i, false, &programs).map_err(js);
        let fighters = [actor(0)?, actor(1)?];
        Ok(Self {
            gpu,
            fighters,
            stage,
            motions,
            director: Director::default(),
            bout: Bout::new(Mode::Practice),
            swap: false,
            focus: 0.,
            distance: 0.,
        })
    }
}

#[wasm_bindgen]
impl OpenMat {
    pub fn reset(&mut self, mode: u8, swap: bool, armed: bool) {
        let mode = match mode {
            1 => Mode::Counter,
            2 => Mode::Spar,
            3 => Mode::Versus,
            _ => Mode::Practice,
        };
        self.bout = if armed {
            Bout::armed(mode)
        } else {
            Bout::new(mode)
        };
        for fighter in &mut self.fighters {
            fighter.reset_practice_trail();
        }
        self.swap = swap;
        self.director = Director::default();
        self.distance = 0.;
        self.focus = 0.;
    }

    #[wasm_bindgen(getter)]
    pub fn hz(&self) -> u16 {
        rules::HZ
    }

    pub fn step(&mut self, p1: u16, p2: u16) -> Result<(), JsValue> {
        let scene = self.gpu.scene_mut();
        let first = usize::from(self.swap);
        let rigs = [
            self.fighters[first].measurements(scene).map_err(js)?,
            self.fighters[1 - first].measurements(scene).map_err(js)?,
        ];
        self.director
            .step(&self.motions, &mut self.bout, &rigs, [p1, p2]);
        Ok(())
    }

    /// The HUD observes resolved state. Keep timing windows in the Rust rules.
    pub fn status(&self) -> String {
        status(&self.bout)
    }

    /// Project the rendered bones for offline review. Coordinates use drawing
    /// buffer pixels. Visibility means inside the frustum, including occluded joints.
    pub fn joints(&self) -> Result<String, JsValue> {
        let (width, height) = self.gpu.size();
        let projection = super::clip::View::new(&self.gpu).map_err(js)?.projection;
        let scene = self.gpu.scene();
        let mut players = Vec::with_capacity(2);
        for i in 0..2 {
            let fighter = &self.fighters[i ^ usize::from(self.swap)];
            let skin = fighter.practice_joints(scene).map_err(js)?;
            let mut joints = Vec::with_capacity(skin.len());
            for &id in &skin {
                let joint = scene.get(id).map_err(js)?;
                let parent = joint
                    .parent()
                    .filter(|id| skin.contains(id))
                    .map(|id| scene.get(id).map(|p| &p.name))
                    .transpose()
                    .map_err(js)?;
                let clip = projection * joint.matrix_world.w_axis;
                let ndc = clip.truncate() / clip.w.max(1e-7);
                joints.push(serde_json::json!({
                    "name": joint.name, "parent": parent,
                    "x": (ndc.x + 1.) * 0.5 * f64::from(width),
                    "y": (1. - ndc.y) * 0.5 * f64::from(height),
                    "visible": clip.w > 0. && ndc.abs().max_element() <= 1.
                }));
            }
            players.push(serde_json::json!({ "joints": joints }));
        }
        Ok(serde_json::json!({ "width": width, "height": height, "players": players }).to_string())
    }

    pub fn draw(
        &mut self,
        fraction: f64,
        elapsed_ms: f64,
        reduced: bool,
        view: f64,
    ) -> Result<(), JsValue> {
        if ![fraction, elapsed_ms, view].iter().all(|n| n.is_finite()) {
            return Err(js("Invalid camera time"));
        }
        let stopped = self.bout.hit_stop > 0;
        let alpha = if stopped || self.bout.winner.is_some() {
            0.
        } else {
            fraction.clamp(0., 1.)
        };
        let tick = if stopped {
            self.bout.feedback.tick
        } else {
            self.bout.tick
        };
        let clock = (f64::from(tick) + alpha) / f64::from(rules::HZ);
        self.gpu.resize_to_canvas().map_err(js)?;
        let (w, h) = self.gpu.size();
        let aspect = f64::from(w) / f64::from(h.max(1));
        let camera = self.gpu.camera_node();
        let scene = self.gpu.scene_mut();
        let first = usize::from(self.swap);
        let rigs = [
            self.fighters[first].measurements(scene).map_err(js)?,
            self.fighters[1 - first].measurements(scene).map_err(js)?,
        ];
        let poses = self
            .director
            .sample(&self.motions, &self.bout, &rigs, alpha);
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut shadows = [[0.; 4]; 6];
        for (i, p) in poses.iter().enumerate() {
            let hip = p.frame.hips + rigs[i].rest;
            let head = rigs[i].head_point(p);
            lo = lo.min(head.z - 0.15);
            hi = hi.max(head.z + 0.15);
            lo = lo.min(hip.z);
            hi = hi.max(hip.z);
            shadows[i] = [hip.z as f32, -hip.x as f32, hip.y as f32, 0.];
            for (j, foot) in p.soles.iter().enumerate() {
                shadows[2 + i * 2 + j] = [foot.z as f32, -foot.x as f32, foot.y as f32, 0.];
                lo = lo.min(foot.z);
                hi = hi.max(foot.z);
            }
        }
        for (i, p) in poses.iter().enumerate() {
            let reaction = crate::sparring::reaction(&self.bout, i, f64::from(tick) + alpha);
            self.fighters[i ^ first]
                .practice(scene, p, clock, reaction)
                .map_err(js)?;
            self.fighters[i ^ first]
                .practice_effects(scene, p, reduced)
                .map_err(js)?;
        }
        if let NodeKind::Mesh(m) = &mut scene.get_mut(self.stage).map_err(js)?.kind {
            Arc::make_mut(&mut m.materials[0])
                .properties_mut()
                .vertex_uniforms[..6]
                .copy_from_slice(&shadows);
        }
        let lens = &mut scene.get_mut(camera).map_err(js)?.kind;
        if let NodeKind::Camera(Camera::Perspective(c)) = lens {
            c.aspect = aspect;
        }
        let middle = (lo + hi) * 0.5;
        let ease = if self.distance == 0. {
            1.
        } else {
            1. - (-elapsed_ms.clamp(0., 100.) * 0.009).exp()
        };
        let spread = if reduced {
            self.bout.gap() as f64 / 1000. + 1.65
        } else {
            hi - lo + 0.98
        };
        let lifting = matches!(
            self.bout.players[0].action,
            Action::Shoulder | Action::Hip | Action::Slam
        );
        // Keep the blade in view during the overhead windup and recovery.
        let distance = (if self.bout.armed {
            6.05_f64
        } else if lifting || reduced {
            5.45_f64
        } else {
            4.78_f64
        })
        .max((spread + 0.23) / (0.52 * aspect.max(0.15)));
        self.focus += (middle - self.focus) * ease;
        self.distance += (distance - self.distance) * ease;
        // A fast shot can outrun a damped pan on a narrow screen.
        let margin = if self.bout.armed { 0.82 } else { 0.38 };
        let required = (hi - self.focus).max(self.focus - lo) + margin;
        self.distance = self.distance.max(required / (0.26 * aspect.max(0.15)));
        // The drag control limits its orbit. Review cameras can inspect the far side.
        let yaw = view;
        let center = Vector3::new(self.focus, if self.bout.armed { 1.24 } else { 0.88 }, 0.);
        scene.get_mut(camera).map_err(js)?.position =
            center + Vector3::new(yaw.sin(), 0.135, yaw.cos()) * self.distance;
        scene.look_at(camera, center).map_err(js)?;
        self.gpu.present_resized(CanvasOutput::Direct).map_err(js)
    }
}

/// One source of timing and control cues for room matches and drills.
pub(super) fn status(b: &Bout) -> String {
    let feedback = b.feedback;
    let movement = b.street_move_in();
    // When pushing off, both actors may already be in the Rise pose.
    // Start the solo track at the expected age at release, not the
    // earlier pose in this snapshot.
    let fall = movement.and_then(|ticks| {
        let turn = landing_turn(b)?;
        let mut receiver = b.players[1];
        receiver.age = receiver.age.saturating_add(ticks);
        Some((released_knockdown(&receiver, false), turn))
    });
    let actions = b.players.map(|p| p.action.spec(b.armed));
    let pair = b.exchange;
    let window = pair.and_then(|p| match p.action {
        Action::Clinch => Some((b.grip_open(), GRIP_END - 1)),
        Action::Control => Some((BRIDGE_OPEN, BRIDGE_END)),
        Action::Ground => p.action.impact().map(|end| (0, end - 1)),
        a if a.reversible() && !p.counter => Some((REVERSE_OPEN, REVERSE_END)),
        _ => None,
    });
    serde_json::json!({
        "canMove": movement == Some(0), "exitFall": fall,
        "moveInMs": movement.map(|ticks| (u32::from(ticks) * 1000).div_ceil(u32::from(rules::HZ))),
        "hitStop": b.hit_stop, "canCancel": b.players.map(|p| p.can_cancel()),
        "mode": b.mode as u8, "tick": b.tick, "winner": b.winner,
        "health":b.players.map(|p|p.health), "gap":b.gap(), "face":b.facing(0),
        "action":b.players.map(|p|format!("{:?}",p.action)),
        "age":b.players.map(|p|p.age),
        "armed": b.armed,
        "cue": actions.map(|a| a.contact),
        "active": actions.map(|a| a.active),
        "reach": actions.map(|a| a.reach),
        "maxReach": ([Action::Slash,Action::Cleave,Action::Bash].map(|a|a.spec(true).reach).into_iter().max()),
        "parry":b.players.map(|p|p.parry),
        "parryReady": b.players.map(|p|p.parry_ready()),
        "reversalTicks": if b.armed {rules::PARRY_TICKS} else {rules::WRESTLE_REVERSAL},
        "slip":b.players.map(|p|p.slip_delay),
        "lead":pair.map(|p|p.lead),
        "mount":b.mount_choice(),
        "window":window,
        "event":{"serial":feedback.serial,"tick":feedback.tick,"who":feedback.who,
            "kind":format!("{:?}",feedback.kind),"action":format!("{:?}",feedback.action),"points":feedback.points}
    }).to_string()
}
