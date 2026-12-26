//! Vesper players share imported geometry and textures. Bind a fresh hierarchy
//! and mixer for each player, then sample it from distance travelled.
use super::{Arc, NodeKind, Object3D, Quaternion, ShaderProgram};
use distributed_game_three::three_rs_wasm::{
    animation::{AnimationMixer, Clip, LoopMode, Property},
    gltf::{import_animated, AnimatedGltf},
    scene::Scene,
    shader::DEFAULT_HOOKS,
    shadow::ShadowProgram,
};
use std::f64::consts::{FRAC_PI_2, TAU};
mod trail;
mod travel;

pub(super) struct Programs {
    color: Arc<ShaderProgram>,
    shadow: Option<Arc<ShadowProgram>>,
}

impl Programs {
    pub async fn new(gpu: &super::GpuApp, habitats: bool) -> Result<Self, String> {
        let color = gpu
            .compile_output_shader(include_str!("avatar/output.wgsl"))
            .await
            .map_err(error)?;
        // Only the display transfer is custom. The depth pass must preserve
        // the same built-in GPU skinning and morph evaluation.
        let shadow = if habitats {
            Some(Arc::new(
                ShadowProgram::new(gpu.renderer(), DEFAULT_HOOKS)
                    .await
                    .map_err(error)?,
            ))
        } else {
            None
        };
        Ok(Self {
            color: Arc::new(color),
            shadow,
        })
    }
}

pub(super) struct Models([AnimatedGltf; 2]);

impl Models {
    pub fn load(kael: &[u8], lyra: &[u8]) -> Result<Self, String> {
        Ok(Self([decode(kael)?, decode(lyra)?]))
    }

    pub fn spawn(
        &self,
        scene: &mut Scene,
        parent: Object3D,
        index: usize,
        shadows: bool,
        program: &Programs,
    ) -> Result<Avatar, String> {
        let instance = self.0[index].clone().instantiate(scene).map_err(error)?;
        let mount = scene.insert(NodeKind::Group);
        scene.add(parent, mount).map_err(error)?;
        let model = scene.insert(NodeKind::Group);
        scene.add(mount, model).map_err(error)?;
        // +Z in the GLB maps to the bow (+X). The mount supplies the game's
        // heading and, on water, the pitch and roll of the hull.
        scene.get_mut(model).map_err(error)?.quaternion = Quaternion::from_rotation_y(FRAC_PI_2);
        for &root in &instance.roots {
            scene.add(model, root).map_err(error)?;
        }
        for &handle in &instance.meshes {
            let mesh = scene.get_mut(handle).map_err(error)?;
            mesh.cast_shadow = shadows;
            mesh.receive_shadow = shadows;
            if let NodeKind::Mesh(m) = &mut mesh.kind {
                let properties = Arc::make_mut(&mut m.materials[0]).properties_mut();
                properties.vertex_program = Some(Arc::clone(&program.color));
                properties.shadow_program.clone_from(&program.shadow);
            }
        }
        let mut mixer = AnimationMixer::default();
        let mut face = Clip {
            name: "Face".into(),
            tracks: Vec::new(),
        };
        let mut clips = instance.clips;
        for name in CLIPS {
            let index = clips
                .iter()
                .position(|c| c.name == name)
                .ok_or("missing player animation")?;
            let mut body = Arc::unwrap_or_clone(clips.swap_remove(index));
            // Give eyes and morphs a clock independent of footstep phase.
            let (expression, joints) = body.tracks.into_iter().partition(|track| {
                track.property == Property::Weights
                    || scene
                        .get(track.target)
                        .is_ok_and(|n| matches!(n.name.as_str(), "left_eye" | "right_eye"))
            });
            body.tracks = joints;
            if name == "Idle" {
                face.tracks = expression;
            }
            let action = mixer.play(Arc::new(body)).map_err(error)?;
            if name == "Slash" {
                mixer.actions[action].looping = LoopMode::Once;
            }
        }
        mixer.play(Arc::new(face)).map_err(error)?;
        let travel = travel::Travel::new(scene, &instance.nodes, &instance.meshes)?;
        let twist = crate::twist::Rig::new(scene, &instance.nodes)?;
        Ok(Avatar {
            mount,
            meshes: instance.meshes,
            mixer,
            twist,
            trail: trail::Trail::new(scene, model, &instance.nodes)?,
            performance: Default::default(),
            motion: Default::default(),
            travel,
            index,
            visible: false,
        })
    }
}

const CLIPS: [&str; 3] = ["Idle", "Walk", "Slash"];

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// Resolve images by image index, not by the order of their buffer views.
// Only the two bundled, self-contained GLBs are accepted.
fn decode(bytes: &[u8]) -> Result<AnimatedGltf, String> {
    let mut asset = gltf::Gltf::from_slice(bytes).map_err(error)?;
    let bin = asset.blob.take().ok_or("missing avatar BIN chunk")?;
    if asset.buffers().len() != 1
        || asset.skins().len() != 1
        || !CLIPS
            .iter()
            .all(|name| asset.animations().any(|a| a.name() == Some(*name)))
    {
        return Err("invalid Vesper avatar rig or animation set".into());
    }
    let images = asset
        .images()
        .map(|image| {
            let gltf::image::Source::View { view, .. } = image.source() else {
                return Err("external avatar texture");
            };
            bin.get(view.offset()..view.offset() + view.length())
                .map(<[u8]>::to_vec)
                .ok_or("invalid avatar texture view")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let data = import_animated(&asset, &[bin], &images).map_err(error)?;
    // Track validation runs at instantiation. Reject a bad pack before it
    // can interrupt a live sync or replace the existing player models.
    let mut scene = Scene::new();
    let instance = data.clone().instantiate(&mut scene).map_err(error)?;
    travel::Travel::new(&scene, &instance.nodes, &instance.meshes)?;
    crate::twist::Rig::new(&scene, &instance.nodes)?;
    let root = *instance.roots.first().ok_or("missing player root")?;
    trail::Trail::new(&scene, root, &instance.nodes)?;
    Ok(data)
}

pub(super) struct Avatar {
    pub mount: Object3D,
    twist: crate::twist::Rig,
    trail: trail::Trail,
    performance: crate::performance::Performance,
    meshes: Vec<Object3D>,
    mixer: AnimationMixer,
    motion: crate::locomotion::Motion,
    travel: travel::Travel,
    index: usize,
    pub visible: bool,
}

pub(super) struct Tick<'a> {
    pub entity: &'a super::Drawn,
    pub distance: f32,
    pub dt: f64,
    pub reduced: bool,
}

impl Avatar {
    pub fn count(&self, stats: &mut [u32; 12]) {
        if self.visible {
            stats[0] += 1;
            stats[1 + self.index] += 1;
            stats[3] += u32::from(self.mixer.actions[1].weight > 0.05);
            stats[4] += u32::from(self.mixer.actions[2].weight > 0.);
            for (count, active) in stats[5..].iter_mut().zip(self.performance.active()) {
                *count += u32::from(active);
            }
            if self.mixer.actions[2].weight > 0. {
                stats[7 + usize::from(self.travel.melee.cut())] += 1;
            }
            stats[11] += u32::from(self.travel.melee.guarding());
        }
    }

    pub fn update(
        &mut self,
        scene: &mut Scene,
        pose: &crate::pose::Uniforms,
        tick: Tick<'_>,
        surface: impl Fn(f64, f64) -> Option<f64>,
    ) -> Result<(), String> {
        let Tick {
            entity,
            distance,
            dt,
            reduced,
        } = tick;
        let length = self.travel.leg_length();
        let on_foot =
            !entity.airborne && !entity.dead && entity.travel & game_sim::mobpit::living::MODE == 0;
        self.motion.advance(
            crate::locomotion::Sample {
                distance: distance.into(),
                velocity: [entity.vx.into(), entity.vy.into()],
                face: entity.face.into(),
                held: entity.held,
                grounded: on_foot,
                attacking: entity.swing > 0,
                // Aiming independently of the movement stick also applies to
                // the controlled player's guard and directional dodge.
                replica: !entity.mine
                    || entity.defense > 0
                    || entity.dash > 0
                    || self.travel.melee.evading(),
                strike: pose[1][2] == 0.,
            },
            dt,
            length,
        );
        scene.get_mut(self.mount).map_err(error)?.quaternion =
            Quaternion::from_rotation_y(self.motion.heading);
        let clock = f64::from(pose[0][0]);
        let [_, dead, phase, _] = pose[2].map(f64::from);
        let (attack, time) = self.motion.slash();
        let attack = attack * (1. - dead);
        let moving = self.motion.moving * (1. - dead);
        let walk = moving * (1. - attack);
        if !entity.held {
            self.travel.melee.advance(
                crate::melee::Action {
                    combo: entity.combo,
                    defense: entity.defense,
                    dashing: entity.dash > 0,
                    direction: f64::from(entity.vy.atan2(entity.vx) - entity.face),
                    strike: pose[1][2] == 0.,
                    on_foot,
                },
                dt,
            );
            self.performance.advance(
                crate::performance::Events {
                    hp: entity.hp,
                    shot: entity.shot,
                    dash: entity.dash,
                    vz: entity.vz.into(),
                    air: entity.airborne,
                    dead: entity.dead,
                },
                dt,
                attack,
            );
        }
        let [idle, gait, slash, face] = &mut self.mixer.actions[..] else {
            unreachable!()
        };
        idle.time = clock + phase / TAU * idle.clip.duration();
        face.time = idle.time;
        idle.weight = (1. - walk - attack).max(0.);
        gait.time = self.motion.phase * gait.clip.duration();
        gait.weight = walk;
        slash.time = time;
        slash.weight = attack;
        self.mixer.update(scene, 0.).map_err(error)?;
        self.twist.decode(scene)?;
        self.travel
            .animate(scene, &self.motion, &self.performance, pose, surface)?;
        self.twist.apply(scene)?;
        self.trail
            .update(scene, entity, &self.motion, &self.travel.melee, reduced)?;
        for &id in &self.meshes {
            let mesh = scene.get_mut(id).map_err(error)?;
            if mesh.morph_weights.len() == 12 {
                // Vesper's Blink, JawOpen, Squint and Snarl. Preserve the
                // natural and player-authored expressions beneath the overlay.
                let pain = self.performance.pain();
                let fallen = self.performance.falling();
                for (index, value) in [
                    (1, fallen),
                    (3, 0.45 * pain),
                    (
                        5,
                        0.5 * pain + 0.25 * attack + 0.15 * self.travel.melee.brace(),
                    ),
                    (8, 0.38 * attack),
                ] {
                    let weight = &mut mesh.morph_weights[index];
                    *weight += (1. - *weight) * value;
                }
            }
            if let NodeKind::Mesh(m) = &mut mesh.kind {
                super::apply_pose(m, pose);
            }
        }
        Ok(())
    }
}
