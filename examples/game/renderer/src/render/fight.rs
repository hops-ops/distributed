//! Drive the two existing room avatars from the same accepted input history.
//! Motion and camera can interpolate, but never synthesize a combat decision.
use super::{
    revolved, sparring::status, Arc, Body, Color, Drawn, GpuApp, HashMap, Material, Mesh,
    MeshPhongMaterial, NodeKind, Object3D, Quaternion, ShaderProgram, Vector3,
};
use crate::sparring::{Bank, Director};
use game_sim::mobpit::{
    fight::Playback,
    sparring::{Action, Bout, Mode, HZ},
};

pub(super) struct Fights {
    canvas: Arc<ShaderProgram>,
    bank: Option<Bank>,
    tracks: HashMap<String, Track>,
    pub camera: Option<Camera>,
}

struct Track {
    director: Director,
    bout: Bout,
    frame: Playback,
    actors: [Option<String>; 2],
    yaw: f64,
    local: bool,
    time: f64,
    pan: f64,
    distance: f64,
    height: f64,
    mat: Option<Object3D>,
}

#[derive(Clone, Copy)]
pub(super) struct Camera {
    origin: Vector3,
    yaw: f64,
    pan: f64,
    distance: f64,
    span: f64,
    height: f64,
}

impl Camera {
    pub fn view(self, aspect: f64) -> (Vector3, Vector3) {
        let q = Quaternion::from_rotation_y(self.yaw);
        let target = self.origin + q * Vector3::new(self.pan, self.height, 0.);
        // Reserve room on narrow screens for outstretched hands and blades.
        let distance = self.distance.max(self.span / (0.51 * aspect.max(0.18)));
        let tilt = 0.26 + 0.58 * (0.83 - self.height).max(0.);
        let eye = target + q * Vector3::new(-0.16, tilt, (0.974 - tilt * tilt).sqrt()) * distance;
        (eye, target)
    }
}

impl Fights {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let canvas = gpu
            .compile_output_shader(include_str!("fight.wgsl"))
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self {
            canvas: Arc::new(canvas),
            bank: None,
            tracks: HashMap::new(),
            camera: None,
        })
    }

    pub fn install(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.bank = Some(Bank::parse(bytes)?);
        Ok(())
    }

    pub fn observe(&mut self, key: &str, bytes: &[u8]) -> Result<String, String> {
        let frame = Playback::decode(bytes).ok_or("Invalid fight checkpoint")?;
        let mut latest = frame.base.clone();
        for &input in frame.inputs() {
            latest.step([input, 0]);
        }
        let track = self.tracks.entry(key.into()).or_insert_with(|| Track {
            director: Director::default(),
            bout: frame.base.clone(),
            frame: frame.clone(),
            actors: [None, None],
            yaw: 0.,
            local: false,
            time: f64::from(frame.tick()),
            pan: 0.,
            distance: 0.,
            height: 0.91,
            mat: None,
        });
        if track.bout.tick < frame.base.tick || track.bout.tick > frame.tick() {
            // Suspended tab, late baseline or reconnect. Decode at most the
            // small checkpoint window, never the full age of a match.
            track.bout = frame.base.clone();
            track.director = Director::default();
            track.time = f64::from(frame.tick());
        }
        track.frame = frame;
        Ok(status(&latest))
    }

    pub fn bind(&mut self, key: &str, side: usize, actor: &Drawn) {
        if let Some(track) = self.tracks.get_mut(key) {
            if let Some(slot) = track.actors.get_mut(side) {
                *slot = Some(actor.k.clone());
                track.yaw = f64::from(actor.face);
                track.local |= actor.mine;
            }
        }
    }

    pub fn draw(
        &mut self,
        gpu: &mut GpuApp,
        bodies: &mut HashMap<String, Body>,
        ms: f64,
        reduced: bool,
    ) -> Result<(), String> {
        self.camera = None;
        let Some(bank) = &self.bank else {
            return Ok(());
        };
        for (_, t) in self
            .tracks
            .extract_if(|_, t| t.actors.iter().all(Option::is_none))
        {
            if let Some(mat) = t.mat {
                gpu.scene_mut().dispose(mat).map_err(|e| e.to_string())?;
            }
        }
        if self.tracks.is_empty() {
            return Ok(());
        }
        let scene = gpu.scene_mut();
        for t in self.tracks.values_mut() {
            let local = std::mem::take(&mut t.local);
            let [Some(a), Some(b)] = std::mem::take(&mut t.actors) else {
                continue;
            };
            let [Some(owner), Some(partner)] = bodies.get_disjoint_mut([&a, &b]) else {
                continue;
            };
            let mut origin = scene.get(owner.root).map_err(|e| e.to_string())?.position;
            let (Some(p), Some(q)) = (&mut owner.avatar, &mut partner.avatar) else {
                continue;
            };
            let rigs = [p.measurements(scene)?, q.measurements(scene)?];
            t.director.set_outfits([p.outfit_scale(), q.outfit_scale()]);
            t.director.confirm_knockout(t.frame.knockout);
            // Keep up with a burst of several confirmed ticks. Between them
            // only sample the last segment, without predicting another hit.
            let end = f64::from(t.frame.tick());
            let elapsed = ms.clamp(0., 100.) * 0.001;
            let rate = 1. + (end - t.time - 0.45).clamp(-0.12, 0.38);
            t.time = (t.time + elapsed * f64::from(HZ) * rate).clamp((end - 1.).max(0.), end + 1.);
            while t.bout.winner.is_none()
                && t.bout.tick < t.frame.tick()
                && f64::from(t.bout.tick + 1) <= t.time
            {
                let i = (t.bout.tick - t.frame.base.tick) as usize;
                t.director
                    .step(bank, &mut t.bout, &rigs, [t.frame.inputs()[i], 0]);
            }
            let stopped = t.bout.hit_stop > 0 || t.bout.winner.is_some() || t.bout.tick == 0;
            let alpha = if stopped {
                0.
            } else {
                (t.time - f64::from(t.bout.tick)).clamp(0., 1.)
            };
            let clock = (if t.bout.hit_stop > 0 {
                f64::from(t.bout.feedback.tick)
            } else {
                f64::from(t.bout.tick) + alpha
            }) / f64::from(HZ);
            let poses = t.director.sample(bank, &t.bout, &rigs, alpha);
            partner.down_in_fight = poses[1].knocked_out;
            // The warm-up mat is a room object, shared by spectators. It
            // leaves along with the trainer before the first wave of mobs.
            let lift = if t.bout.mode == Mode::Arena {
                0.
            } else {
                0.135
            };
            origin.y += lift;
            if lift > 0. {
                let mat = if let Some(id) = t.mat {
                    id
                } else {
                    let geometry = revolved(
                        &[
                            (3.22, -0.24),
                            (3.22, -0.014),
                            (3.20, 0.),
                            (3.17, 0.),
                            (0., 0.),
                        ],
                        112,
                    )?;
                    let mut material = MeshPhongMaterial {
                        specular: Color::BLACK,
                        ..Default::default()
                    };
                    material.properties.vertex_program = Some(self.canvas.clone());
                    let id = scene.insert(NodeKind::Mesh(Mesh::new(
                        Arc::new(geometry),
                        Arc::new(Material::Phong(material)),
                    )));
                    t.mat = Some(id);
                    id
                };
                let node = scene.get_mut(mat).map_err(|e| e.to_string())?;
                node.position = origin;
                node.receive_shadow = true;
                if let NodeKind::Mesh(m) = &mut node.kind {
                    let uniforms = &mut Arc::make_mut(&mut m.materials[0])
                        .properties_mut()
                        .vertex_uniforms;
                    for (i, pose) in poses.iter().enumerate() {
                        let hip = pose.frame.hips + rigs[i].rest;
                        uniforms[i] = [hip.z as f32, -hip.x as f32, hip.y as f32, 0.];
                        for (j, foot) in pose.soles.iter().enumerate() {
                            uniforms[2 + i * 2 + j] =
                                [foot.z as f32, -foot.x as f32, foot.y as f32, 0.];
                        }
                    }
                    uniforms[6] = [
                        origin.x as f32,
                        origin.z as f32,
                        t.yaw.sin() as f32,
                        t.yaw.cos() as f32,
                    ];
                }
            }
            if local {
                let middle = (poses[0].frame.hips.z + poses[1].frame.hips.z) * 0.5;
                let span = (poses[0].frame.hips.z - poses[1].frame.hips.z).abs()
                    + if t.bout.armed { 2.12 } else { 1.29 };
                let high = matches!(
                    t.bout.players[0].action,
                    Action::Shoulder | Action::Hip | Action::Slam
                );
                let head = rigs[0]
                    .head_point(&poses[0])
                    .y
                    .max(rigs[1].head_point(&poses[1]).y);
                let low = if reduced {
                    0.
                } else {
                    ((1.49 - head) / 0.61).clamp(0., 1.)
                };
                let distance = if t.bout.armed {
                    5.95
                } else if high || reduced {
                    5.38
                } else {
                    5.26 - 0.94 * low
                };
                let ease = if t.distance == 0. {
                    1.
                } else {
                    1. - (-elapsed * 8.).exp()
                };
                t.pan += (middle - t.pan) * ease;
                t.distance += (distance - t.distance) * ease;
                let focus = if t.bout.armed {
                    1.05
                } else {
                    0.80 + 0.17 * f64::from(high) - 0.38 * low
                };
                t.height += (focus - t.height) * ease;
                self.camera = Some(Camera {
                    height: t.height,
                    origin,
                    yaw: t.yaw,
                    pan: t.pan,
                    distance: t.distance,
                    span,
                });
            }
            for (avatar, pose) in [p, q].into_iter().zip(poses.iter()) {
                let mount = scene.get_mut(avatar.mount).map_err(|e| e.to_string())?;
                mount.position = Vector3::new(0., lift, 0.);
                mount.quaternion = Quaternion::from_rotation_y(t.yaw);
                avatar.paired_pose(scene, pose, clock)?;
                avatar.practice_effects(scene, pose, reduced)?;
            }
        }
        Ok(())
    }
}
