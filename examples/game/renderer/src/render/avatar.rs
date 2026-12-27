//! Vesper players share imported geometry and textures. Bind a fresh hierarchy
//! and mixer for each player, then sample it from distance travelled.
use super::{Arc, Color, NodeKind, Object3D, Quaternion, ShaderProgram};
use crate::wardrobe::Outfit;
use distributed_game_three::three_rs_wasm::{
    animation::{AnimationMixer, Clip, LoopMode, Property},
    gltf::{import_animated, AnimatedGltf},
    scene::Scene,
    shadow::ShadowProgram,
};
use game_sim::{
    mobpit::living,
    vesper::{self, Kit, SWORD},
};
use std::f64::consts::{FRAC_PI_2, TAU};
mod dynamics;
mod package;
mod patterns;
mod trail;
mod travel;

pub(super) struct Programs {
    color: Arc<ShaderProgram>,
    shadow: Option<Arc<ShadowProgram>>,
}

impl Programs {
    pub async fn new(gpu: &super::GpuApp, habitats: bool) -> Result<Self, String> {
        let color = ShaderProgram::with_surface(
            gpu.renderer(),
            concat!(
                include_str!("avatar/deform.wgsl"),
                "\n",
                include_str!("avatar/shade.wgsl"),
                "\n",
                include_str!("avatar/cloth.wgsl"),
                "\n",
                include_str!("avatar/condition.wgsl")
            ),
            include_str!("avatar/surface.wgsl"),
            include_str!("avatar/output.wgsl"),
            &[],
            &[],
        )
        .await
        .map_err(error)?;
        // The depth and color passes must agree on the final silhouette.
        let shadow = if habitats {
            Some(Arc::new(
                ShadowProgram::new(
                    gpu.renderer(),
                    concat!(
                        include_str!("avatar/deform.wgsl"),
                        "\nfn shade(surface:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}"
                    ),
                )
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

pub(super) struct Models([AnimatedGltf; 2], [patterns::Patterns; 2]);

impl Models {
    pub fn load(kael: &[u8], lyra: &[u8]) -> Result<Self, String> {
        // The color atlases use JPEG. Normal and packed data stay lossless.
        distributed_game_three::three_rs_wasm::material::install_image_codecs();
        Ok(Self([decode(kael)?, decode(lyra)?], Default::default()))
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
                // Both WebGPU views use 4x MSAA. Keep depth writes and
                // let the mask cover individual samples along a strand.
                if mesh.name.starts_with("Flyaways_") {
                    properties.alpha_to_coverage = true;
                    properties.alpha_test = 0.11;
                } else if mesh.name == "Brows" || mesh.name.starts_with("Hairline_") {
                    properties.alpha_to_coverage = true;
                }
            }
        }
        let mut mixer = AnimationMixer::default();
        let mut face = Clip {
            name: "Face".into(),
            tracks: Vec::new(),
        };
        let mut clips = instance.clips;
        let mut grip = Vec::new();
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
            if name == "Slash" {
                // The sword uses one fixed hilt. Preserve its actual finger
                // curl while walking, hovering or guarding with the shield.
                for track in &body.tracks {
                    if track.property == Property::Rotation
                        && scene
                            .get(track.target)
                            .is_ok_and(|j| j.name.starts_with("right_hand_"))
                    {
                        let v = track.sample(0.).map_err(error)?;
                        let right = scene.get(track.target).map_err(error)?;
                        let name = right.name.replacen("right_", "left_", 1);
                        let left = instance
                            .nodes
                            .iter()
                            .copied()
                            .find(|&id| scene.get(id).is_ok_and(|n| n.name == name));
                        grip.push((
                            track.target,
                            left,
                            Quaternion::from_xyzw(v[0], v[1], v[2], v[3]),
                        ));
                    }
                }
            }
            if name == "Idle" {
                face.tracks = expression;
            }
            let action = mixer.play(Arc::new(body)).map_err(error)?;
            if name == "Slash" {
                mixer.actions[action].looping = LoopMode::Once;
            }
        }
        mixer.play(Arc::new(face)).map_err(error)?;
        let travel = travel::Travel::new(scene, &instance.nodes)?;
        let twist = crate::twist::Rig::new(scene, &instance.nodes)?;
        Ok(Avatar {
            mount,
            model,
            grip,
            outfit: None,
            patterns: self.1[index].clone(),
            flight: 0.,
            lean: 0.,
            meshes: instance.meshes,
            mixer,
            twist,
            trail: trail::Trail::new(scene, model, &instance.nodes)?,
            performance: Default::default(),
            motion: Default::default(),
            dynamics: dynamics::Dynamics::new(scene, model, &travel, index)?,
            travel,
            solid: None,
            index,
            visible: false,
        })
    }
}

const CLIPS: [&str; 5] = ["Idle", "Walk", "Slash", "Combo", "Flight"];

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// Resolve images by image index, not by the order of their buffer views.
// Only the two bundled, self-contained GLBs are accepted.
fn decode(bytes: &[u8]) -> Result<AnimatedGltf, String> {
    let (asset, bin) = document(bytes)?;
    let images = images(&asset, &bin)?
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect::<Vec<_>>();
    validate(import_animated(&asset, &[bin], &images).map_err(error)?)
}

fn document(bytes: &[u8]) -> Result<(gltf::Gltf, Vec<u8>), String> {
    let mut asset = gltf::Gltf::from_slice(bytes).map_err(error)?;
    let bin = asset.blob.take().ok_or("missing avatar BIN chunk")?;
    // Portable GLBs default to an everyday outfit. Traverse the union of
    // scene roots once so all fitted options share a single armature.
    let mut doc = asset.document.into_json();
    let mut roots = doc
        .scenes
        .iter()
        .flat_map(|s| s.nodes.iter().copied())
        .collect::<Vec<_>>();
    roots.sort_unstable_by_key(|node| node.value());
    roots.dedup_by_key(|node| node.value());
    doc.scenes
        .first_mut()
        .ok_or("missing wardrobe scenes")?
        .nodes = roots;
    asset.document = gltf::Document::from_json(doc).map_err(error)?;
    if asset.buffers().len() != 1
        || asset.skins().len() != 1
        || !CLIPS
            .iter()
            .all(|name| asset.animations().any(|a| a.name() == Some(*name)))
    {
        return Err("invalid Vesper avatar rig or animation set".into());
    }
    Ok((asset, bin))
}

fn images<'a>(asset: &gltf::Gltf, bin: &'a [u8]) -> Result<Vec<&'a [u8]>, String> {
    asset
        .images()
        .map(|image| {
            let gltf::image::Source::View { view, .. } = image.source() else {
                return Err("external avatar texture".to_string());
            };
            bin.get(view.offset()..view.offset().saturating_add(view.length()))
                .ok_or_else(|| "invalid avatar texture view".to_string())
        })
        .collect()
}

fn validate(data: AnimatedGltf) -> Result<AnimatedGltf, String> {
    // Track validation runs at instantiation. Reject a bad pack before it
    // can interrupt a live sync or replace the existing player models.
    let mut scene = Scene::new();
    let instance = data.clone().instantiate(&mut scene).map_err(error)?;
    travel::Travel::new(&scene, &instance.nodes)?;
    for part in [
        "Sports_top",
        "Boxers",
        "Crew neck T-shirt",
        "Training_shorts",
        "Body_0",
        "Underlayer_0",
        "Tunic_Textile",
        "Blade_Metal",
        "Shield_Metal",
        "Roots",
        "Groom_15",
        "coat_2_Shell_Leather",
        "Trousers_Leather",
        "feet_6_Leather",
        "sword_5_Metal",
        "shield_3_Metal",
        "glasses_3_Glow_Steel",
    ] {
        if !instance
            .meshes
            .iter()
            .any(|&id| scene.get(id).is_ok_and(|m| m.name == part))
        {
            return Err(format!("missing Vesper part {part}"));
        }
    }
    crate::twist::Rig::new(&scene, &instance.nodes)?;
    let root = *instance.roots.first().ok_or("missing player root")?;
    trail::Trail::new(&scene, root, &instance.nodes)?;
    Ok(data)
}

pub(super) struct Avatar {
    pub mount: Object3D,
    model: Object3D,
    grip: Vec<(Object3D, Option<Object3D>, Quaternion)>,
    outfit: Option<Outfit>,
    patterns: patterns::Patterns,
    pub(super) flight: f64,
    lean: f64,
    twist: crate::twist::Rig,
    trail: trail::Trail,
    performance: crate::performance::Performance,
    meshes: Vec<Object3D>,
    mixer: AnimationMixer,
    motion: crate::locomotion::Motion,
    travel: travel::Travel,
    /// What the last strike met, in the world.
    solid: Option<crate::melee::Solid>,
    dynamics: dynamics::Dynamics,
    index: usize,
    pub visible: bool,
}

pub(super) struct Tick<'a> {
    pub entity: &'a super::Drawn,
    pub distance: f32,
    pub camera_distance: f64,
    pub dt: f64,
    pub reduced: bool,
    /// What a strike that begins now will meet, in the world.
    pub solid: Option<crate::melee::Solid>,
    pub wind: super::Vector3,
}

impl Avatar {
    pub(super) fn focus(&self, scene: &Scene) -> Result<super::Vector3, String> {
        self.dynamics.focus(scene)
    }

    fn dress(&mut self, scene: &mut Scene, outfit: Outfit) -> Result<(), String> {
        if self.outfit == Some(outfit) {
            return Ok(());
        }
        let root = scene.get_mut(self.model).map_err(error)?;
        root.scale = super::Vector3::from_array(outfit.scale());
        root.matrix_world_needs_update = true;
        let (target, base) = outfit.skin();
        let skin = Color(Color::from_hex(target).0 / Color::from_hex(base).0);
        for &id in &self.meshes {
            let node = scene.get_mut(id).map_err(error)?;
            node.visible = outfit.visible(&node.name);
            if !node.visible {
                continue;
            }
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                self.patterns.fit(
                    &node.name,
                    &mut mesh.geometry,
                    &mut node.morph_weights,
                    self.index,
                    outfit.physique,
                )?;
                let properties = Arc::make_mut(&mut mesh.materials[0]).properties_mut();
                if matches!(node.name.as_str(), "Face" | "Toes") || node.name.starts_with("Body_") {
                    properties.color = skin;
                }
                properties.vertex_uniforms[6] = outfit.pigment(&node.name);
                properties.vertex_uniforms[7][0] = outfit.fabric(&node.name);
                properties.vertex_uniforms[7][1] = f32::from(outfit.close);
                let channel = |shift: u32| ((target >> shift) & 255) as f32 / 255.;
                let style = match node.name.as_str() {
                    "Braided_knot" | "Flyaways_1" => 1.,
                    "Side_part" | "Flyaways_2" => 2.,
                    "Ponytail" | "Flyaways_4" => 4.,
                    "Mohawk" | "Flyaways_5" => 5.,
                    "Face" | "Roots" => outfit.kit.haircut(outfit.look) as f32,
                    n if n.starts_with("Groom_") || n.starts_with("Flyaways_") => {
                        outfit.kit.haircut(outfit.look) as f32
                    }
                    n if n.starts_with("Trousers") || n.starts_with("legs_") => {
                        outfit.kit.get(vesper::LEGS) as f32
                    }
                    n if n.starts_with("coat_") => outfit.kit.get(vesper::COAT) as f32,
                    n if n.contains("_Glow_") => 30.,
                    n if n.contains("_Lens_") => 31.,
                    "Training_shorts" | "Brows" => 1.,
                    _ => 0.,
                };
                properties.vertex_uniforms[8] = [channel(16), channel(8), channel(0), style];
                properties.vertex_uniforms[9][3] =
                    outfit.wear_slot(&node.name).map_or(-1., |slot| slot as f32);
            }
        }
        self.travel.equip(outfit);
        self.outfit = Some(outfit);
        Ok(())
    }

    pub fn count(&self, stats: &mut [u32; 12]) {
        if self.visible {
            stats[0] += 1;
            stats[1 + self.index] += 1;
            stats[3] += u32::from(self.mixer.actions[1].weight > 0.05);
            let attacking = self.mixer.actions[2].weight > 0. || self.mixer.actions[3].weight > 0.;
            stats[4] += u32::from(attacking);
            for (count, active) in stats[5..].iter_mut().zip(self.performance.active()) {
                *count += u32::from(active);
            }
            if attacking {
                stats[7 + usize::from(self.travel.melee.cut())] += 1;
            }
            stats[11] += u32::from(self.travel.melee.guarding());
        }
    }

    pub(super) fn carry(&mut self, pose: Option<crate::firearms::carry::Carry>) {
        self.travel.firearm = pose;
    }

    pub(super) fn heading(&self) -> f64 {
        self.motion.heading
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
            camera_distance,
            dt,
            reduced,
            solid,
            wind,
        } = tick;
        let outfit = Outfit {
            look: entity
                .look
                .unwrap_or_else(|| vesper::starter(if self.index == 0 { "Kael" } else { "Lyra" })),
            kit: {
                let gear = entity.gear.unwrap_or(vesper::EVERYDAY);
                if self.travel.firearm.is_some() {
                    Kit(vesper::SHIELD.set(SWORD.set(gear, 0), 0))
                } else {
                    Kit(gear)
                }
            },
            physique: entity.physique,
            close: camera_distance
                < if self.outfit.is_some_and(|o| o.close) {
                    10.
                } else {
                    8.
                },
            stowed: entity.ride.is_some()
                || pose[1][2] < 0. && pose[4][0] + pose[4][1] + pose[4][2] >= 0.5,
        };
        self.dress(scene, outfit)?;
        let armed = outfit.kit.has(SWORD);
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
        let mount = scene.get_mut(self.mount).map_err(error)?;
        mount.position = super::Vector3::ZERO;
        mount.quaternion = Quaternion::from_rotation_y(self.motion.heading);
        let clock = f64::from(pose[0][0]);
        let [_, dead, phase, _] = pose[2].map(f64::from);
        let (attack, time) = self.motion.slash();
        let attack = attack * (1. - dead);
        let moving = self.motion.moving * (1. - dead);
        let walk = moving * (1. - attack);
        if !entity.held {
            let flying = entity.travel & living::FLYING != 0 && outfit.kit.flight() && !entity.dead;
            self.flight += (f64::from(flying) - self.flight) * (1. - (-dt * 11.).exp());
            let speed = f64::from(entity.vx.hypot(entity.vy));
            self.lean += ((speed / 4.5).min(1.) - self.lean) * (1. - (-dt * 6.).exp());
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
            if pose[1][2] == 0. {
                self.solid = solid;
            }
            self.travel.melee.solid = self.solid.and_then(|solid| {
                let feet = trail::origin(entity);
                self.travel.before(solid, feet, self.motion.heading)
            });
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
        let [idle, gait, slash, combo, flight, face] = &mut self.mixer.actions[..] else {
            unreachable!()
        };
        idle.time = clock + phase / TAU * idle.clip.duration();
        face.time = idle.time;
        flight.weight = self.flight * (1. - dead) * (1. - attack);
        // Sample the authored hover when stationary, then the lift and
        // bank keys as horizontal speed increases. The room supplies Z.
        flight.time = 0.16 + 2.37 * self.lean + (0.14 + 0.5 * self.lean) * (clock * 1.8).sin();
        idle.weight = (1. - walk - attack).max(0.) * (1. - self.flight);
        gait.time = self.motion.phase * gait.clip.duration();
        gait.weight = walk * (1. - self.flight);
        slash.time = time;
        slash.weight = if armed { attack } else { 0. };
        combo.time = self
            .travel
            .melee
            .punch_time(self.motion.attack_time.unwrap_or(0.));
        combo.weight = if armed { 0. } else { attack };
        let flying = flight.weight;
        self.mixer.update(scene, 0.).map_err(error)?;
        if armed || self.travel.firearm.is_some() || entity.ride.is_some() {
            let hold = entity
                .ride
                .map(|s| super::flight::ramp(0.09, 0.26, s.progress));
            for &(id, mirror, rot) in &self.grip {
                let node = scene.get_mut(id).map_err(error)?;
                node.quaternion = node.quaternion.slerp(rot, hold.unwrap_or(1.));
                node.matrix_world_needs_update = true;
                if let (Some(hand), Some(amount)) = (mirror, hold) {
                    let other = scene.get_mut(hand).map_err(error)?;
                    let pose = Quaternion::from_xyzw(rot.x, -rot.y, -rot.z, rot.w);
                    other.quaternion = other.quaternion.slerp(pose, amount);
                    other.matrix_world_needs_update = true;
                }
            }
        }
        self.twist.decode(scene)?;
        self.travel.animate(
            scene,
            &self.motion,
            &self.performance,
            pose,
            flying,
            surface,
        )?;
        if let Some(ride) = entity.ride {
            self.travel
                .board(scene, self.mount, ride, self.motion.heading)?;
        }
        self.twist.apply(scene)?;
        self.trail
            .lift(scene, if reduced { 0. } else { flying }, self.lean, clock)?;
        self.trail
            .update(scene, entity, &self.motion, &self.travel.melee, reduced)?;
        use vesper::condition::{Body, SOIL, SOOT, SWEAT, WATER};
        let body = Body(entity.condition);
        let bruises: [f32; 4] = std::array::from_fn(|i| body.strength(i));
        let side = if bruises[0].max(bruises[2]) > bruises[1].max(bruises[3]) {
            -1.
        } else {
            1.
        };
        let forward = if bruises[0].max(bruises[1]) >= bruises[2].max(bruises[3]) {
            -1.
        } else {
            1.
        };
        let wet = body
            .strength(WATER)
            .max(((pose[2][3] - 0.97) / 0.58).clamp(0., 1.));
        let gust = 0.76 + 0.16 * (2.13 * clock + phase).sin() + 0.09 * (5.71 * clock + phase).sin();
        let input = crate::secondary::Drivers {
            velocity: super::Vector3::new(
                entity.vx.into(),
                entity.vz.into(),
                -f64::from(entity.vy),
            ),
            wind: wind * gust,
            impact: super::Vector3::new(0.81 * side, 0.1, 0.59 * forward),
            style: outfit.kit.haircut(outfit.look),
            enabled: !reduced && outfit.close,
            held: entity.held,
            wet: wet.into(),
            ..Default::default()
        };
        let shape = self.dynamics.update(
            scene,
            self.model,
            input,
            pose[3][0],
            dt,
            (outfit.kit.get(vesper::NECK) == 1).then_some(clock),
        )?;
        let time = if input.enabled { clock as f32 } else { 0. };
        for &id in &self.meshes {
            let mesh = scene.get_mut(id).map_err(error)?;
            if !mesh.visible {
                continue;
            }
            let count = mesh.morph_weights.len();
            if count == 14
                || (count == 2 && matches!(mesh.name.as_str(), "Mouth" | "Beard" | "Face"))
            {
                mesh.morph_weights[count - 2] = outfit.amount(vesper::FACE);
                mesh.morph_weights[count - 1] = outfit.amount(vesper::NOSE);
            }
            if count == 14 {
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
                let u = &mut Arc::make_mut(&mut m.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                u[7][2] = wet;
                u[7][3] = body.strength(SWEAT);
                u[1] = bruises;
                u[9][0] = body.strength(SOIL);
                u[9][1] = body.strength(SOOT);
                let piece = u[9][3];
                u[9][2] = if piece < 0. {
                    0.
                } else {
                    ((entity.wear >> (4 * piece as u32)) & 15) as f32
                };
                dynamics::uniforms(&shape, u, time);
            }
        }
        Ok(())
    }
}
