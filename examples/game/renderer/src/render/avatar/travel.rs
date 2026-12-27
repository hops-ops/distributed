//! Travel overlays for Vesper's +Z-forward, Y-up skeleton. Every joint
//! touched here has a channel in Idle, Walk and Slash. The animation mixer
//! supplies a fresh local transform before each pass.
use crate::locomotion::{bend, Gait, Leg, Motion};
use crate::melee::Solid;
use crate::motion_bank::{Frame, NAMES};
use crate::performance::Performance;
use crate::pose::{Rowing, Uniforms};
use crate::wardrobe::Outfit;
use distributed_game_three::three_rs_wasm::{
    math::{Quaternion, Vector3},
    scene::{Object3D, Scene},
};
use game_sim::vesper::{SHIELD, SWORD};

struct Side {
    sign: f64,
    bind: Leg,
    leg: Object3D,
    knee: Object3D,
    foot: Object3D,
    shoulder: Object3D,
    arm: Object3D,
    elbow: Object3D,
    hand: Object3D,
    socket: Vector3,
    upper: Vector3,
    fore: Vector3,
    knuckle: Vector3,
    edge: Vector3,
}

pub(super) struct Travel {
    rest: Vector3,
    controls: [Object3D; NAMES.len()],
    hips: Object3D,
    pub(super) spine: [Object3D; 3],
    pub(super) neck: Object3D,
    pub(super) head: Object3D,
    sides: [Side; 2],
    stature: [f64; 3],
    arm_clearance: f64,
    pub melee: crate::melee::Melee,
    pub firearm: Option<crate::firearms::carry::Carry>,
    rig: crate::melee::Rig,
}

impl Travel {
    pub(super) fn right_arm(&self) -> Object3D {
        self.sides[1].arm
    }

    pub(super) fn new(scene: &Scene, nodes: &[Object3D]) -> Result<Self, String> {
        let find = |name: &str| {
            nodes
                .iter()
                .copied()
                .find(|&id| scene.get(id).is_ok_and(|n| n.name == name))
                .ok_or_else(|| format!("missing Vesper joint {name}"))
        };
        let offset = |id| scene.get(id).map(|n| n.position).map_err(|e| e.to_string());
        let spine = [find("spine_1")?, find("spine_2")?, find("spine_3")?];
        let back = [offset(spine[0])?, offset(spine[1])?, offset(spine[2])?];
        let chest = back[0] + back[1] + back[2];
        let side = |prefix: &str, sign| -> Result<Side, String> {
            let joint = |name: &str| find(&format!("{prefix}_{name}"));
            let shoulder = joint("shoulder")?;
            let arm = joint("arm")?;
            let elbow = joint("elbow")?;
            let hand = joint("hand")?;
            let leg = joint("leg")?;
            let knee = joint("knee")?;
            let foot = joint("foot")?;
            Ok(Side {
                sign,
                bind: Leg {
                    socket: offset(leg)?,
                    thigh: offset(knee)?,
                    shin: offset(foot)?,
                    toe: offset(joint("toe_base")?)?,
                },
                leg,
                knee,
                foot,
                shoulder,
                arm,
                elbow,
                hand,
                socket: chest + offset(shoulder)? + offset(arm)?,
                upper: offset(elbow)?,
                fore: offset(hand)?,
                knuckle: offset(joint("hand_middle_1")?)?,
                edge: offset(joint("hand_index_1")?)? - offset(joint("hand_pinky_1")?)?,
            })
        };
        let hips = find("hips")?;
        let mut controls = [hips; NAMES.len()];
        for (id, name) in controls.iter_mut().zip(NAMES) {
            *id = find(name)?;
        }
        let sides = [side("left", 1.)?, side("right", -1.)?];
        let chain = |side: &Side| -> Result<[Vector3; 5], String> {
            let [low, middle, high] = back;
            Ok([low, middle, high, offset(side.shoulder)?, offset(side.arm)?])
        };
        let rig = crate::melee::Rig {
            chain: [chain(&sides[1])?, chain(&sides[0])?],
            upper: [sides[1].upper, sides[0].upper],
            fore: [sides[1].fore, sides[0].fore],
            knuckle: offset(find("right_hand_middle_1")?)?,
            blade: offset(find("right_hand_index_1")?)? - offset(find("right_hand_pinky_1")?)?,
            shield: false,
            sword: false,
        };
        Ok(Self {
            controls,
            rest: offset(hips)?,
            hips,
            spine,
            neck: find("neck")?,
            head: find("head")?,
            sides,
            stature: [1.; 3],
            arm_clearance: 0.,
            melee: Default::default(),
            firearm: None,
            rig,
        })
    }

    pub(super) fn equip(&mut self, outfit: Outfit) {
        self.rig.shield = outfit.kit.has(SHIELD);
        self.rig.sword = outfit.kit.has(SWORD);
        self.stature = outfit.scale();
        use game_sim::vesper::{ARMS, WAIST};
        self.arm_clearance = crate::physique::arm_clearance(
            outfit.physique,
            matches!(outfit.kit.get(WAIST), 1 | 3),
            outfit.kit.has(ARMS),
        );
    }

    /// What is before somebody in the world, in the frame of the rig. Nothing
    /// that they went away from is.
    pub(super) fn before(&self, solid: Solid, feet: Vector3, heading: f64) -> Option<Solid> {
        let back = Quaternion::from_rotation_y(-heading - std::f64::consts::FRAC_PI_2);
        let size = Vector3::from_array(self.stature);
        let at = back * (solid.at - feet) / size;
        (at.z > 0.2 && at.x.hypot(at.z) < 1.9).then_some(Solid {
            at,
            normal: (back * solid.normal / size).normalize(),
            ..solid
        })
    }

    pub(super) fn leg_length(&self) -> f64 {
        self.sides[0].bind.length() * self.stature[1]
    }

    pub(super) fn animate(
        &self,
        scene: &mut Scene,
        motion: &Motion,
        performance: &Performance,
        pose: &Uniforms,
        flying: f64,
        surface: impl Fn(f64, f64) -> Option<f64>,
    ) -> Result<(), String> {
        let gait = motion.gait(self.leg_length());
        let (attack, _) = motion.slash();
        let moving = motion.moving;
        let scale = self.rest.y / 0.9652;
        self.carry(scene, &gait, moving, attack)?;
        let mut body = Frame {
            hips: (scene.get(self.hips).map_err(super::error)?.position - self.rest) / scale,
            q: [Quaternion::IDENTITY; NAMES.len()],
        };
        for (q, id) in body.q.iter_mut().zip(self.controls) {
            *q = scene.get(id).map_err(super::error)?.quaternion;
        }
        let authored = body;
        performance.compose(
            &mut body,
            &gait,
            moving,
            f64::from(pose[0][0] + pose[2][2]),
            attack,
            motion.attack_time.unwrap_or(0.),
        );
        let footwork = self.rig.apply(&self.melee, motion, &mut body);
        // The authored fist and flight controls already include their
        // shoulder, spine and pelvis motion. Preserve the additive reactions.
        if !self.rig.sword {
            for (joint, original) in body.q.iter_mut().take(14).zip(authored.q) {
                *joint = joint.slerp(original, attack);
            }
            body.hips = body.hips.lerp(authored.hips, attack * (1. - moving * 0.65));
        }
        // Blend out the clearance as the authored action takes over.
        // The arm twist helpers and the weapon trail see this same pose.
        let clearance = self.arm_clearance
            * performance.ground_weight()
            * (1. - attack.max(self.melee.brace()).max(footwork.weight()));
        for (arm, sign) in [(7, -1.), (11, 1.)] {
            body.q[arm] = Quaternion::from_rotation_z(sign * clearance) * body.q[arm];
        }
        if flying > 0.001 {
            body.blend(&authored, flying);
        }
        performance.react(&mut body);
        let mut hips = self.rest + body.hips * scale;
        hips += self.rig.meet(&self.melee, &mut body, hips);
        let mut planted = moving.max(footwork.weight()) * performance.ground_weight();
        let mut crawl = 0.;
        let mut crouch = 0.;
        if let Some(carry) = self.firearm {
            carry.pose(
                &self.rig,
                &mut body,
                &mut hips,
                Vector3::from_array(self.stature),
            );
            crawl = carry.crawl;
            crouch = carry.crouch;
            planted = planted.max(crouch + crawl).min(1.);
        }
        if planted > 0.001 {
            let (sin, cos) = motion.heading.sin_cos();
            let contacts = self.sides.each_ref().map(|side| {
                let (ankle, pitch, weight) = side.bind.target(&gait, self.rest);
                let bind = &side.bind;
                let flat = (self.rest + bind.socket + bind.thigh + bind.shin).y;
                let (mut ankle, pitch, weight) =
                    footwork.target(side.sign, self.rest, flat, ankle, pitch, weight);
                ankle.z -= 0.79 * crawl + 0.1 * crouch * side.sign;
                ankle.x += (0.11 * crawl + 0.055 * crouch) * side.sign;
                let pitch = pitch + crawl * 1.1;
                let weight = weight.max(crouch + crawl).min(1.);
                let [width, height, depth] = self.stature;
                let height = surface(
                    ankle.z * depth * cos - ankle.x * width * sin,
                    ankle.z * depth * sin + ankle.x * width * cos,
                )
                .unwrap_or(0.)
                    / height;
                ankle.y += height;
                (ankle, pitch, weight, height)
            });
            // The downhill foot must be able to reach its support.
            hips.y += contacts[0].3.min(contacts[1].3).min(0.) * planted;
            for (side, (ankle, pitch, weight, _)) in self.sides.iter().zip(contacts) {
                let target = side.bind.solve(ankle, pitch, hips, body.q[0]);
                let start = if side.sign < 0. { 14 } else { 18 };
                for (joint, q) in body.q[start..start + 3].iter_mut().zip(target) {
                    *joint = joint.slerp(q, weight * planted);
                }
            }
        }
        scene.get_mut(self.hips).map_err(super::error)?.position = hips;
        for (id, q) in self.controls.into_iter().zip(body.q) {
            let node = scene.get_mut(id).map_err(super::error)?;
            node.quaternion = q;
            node.matrix_world_needs_update = true;
        }
        // A broader torso need not stretch the head, hair or eye sockets.
        let [width, height, depth] = self.stature;
        scene.get_mut(self.head).map_err(super::error)?.scale =
            Vector3::new(width.powf(-0.66), height.powf(-0.55), depth.powf(-0.66));
        if performance.falling() < 0.5 {
            self.apply(scene, pose)?;
        }
        Ok(())
    }

    fn carry(
        &self,
        scene: &mut Scene,
        gait: &Gait,
        moving: f64,
        attack: f64,
    ) -> Result<(), String> {
        if moving < 0.001 {
            return Ok(());
        }
        // The arms keep the GLB's grip and counter-swing. Keep the legs
        // travelling even when the slash takes over the upper body.
        let hips = scene.get_mut(self.hips).map_err(super::error)?;
        hips.position = hips.position.lerp(gait.pelvis(self.rest), moving);
        hips.matrix_world_needs_update = true;
        let weight = moving * (1. - attack);
        let mut pitch = |id, angle| -> Result<(), String> {
            let node = scene.get_mut(id).map_err(super::error)?;
            node.quaternion = Quaternion::from_rotation_x(angle * weight) * node.quaternion;
            node.matrix_world_needs_update = true;
            Ok(())
        };
        pitch(self.spine[0], gait.lean)?;
        pitch(self.neck, -0.78 * gait.lean)?;
        for side in &self.sides {
            // Apply the pump in shoulder space, keeping the sword steady
            // as the forearm flexes. The GLB's bind arms point diagonally.
            let swing = -side.sign * (std::f64::consts::TAU * gait.phase - 0.21).cos();
            let pump = weight * gait.run;
            let arm = (0.20 + 0.18 * swing) * pump - gait.lean * weight;
            let fore = (-0.61 + 0.05 * swing) * pump - gait.lean * weight;
            let wrist = (-0.09 - 0.17 * swing) * pump - gait.lean * weight;
            let mut parent = Quaternion::IDENTITY;
            let mut previous = 0.;
            for (id, angle) in [(side.arm, arm), (side.elbow, fore), (side.hand, wrist)] {
                let joint = scene.get_mut(id).map_err(super::error)?;
                let original = parent * joint.quaternion;
                joint.quaternion =
                    parent.inverse() * Quaternion::from_rotation_x(angle - previous) * original;
                joint.matrix_world_needs_update = true;
                parent = original;
                previous = angle;
            }
        }
        Ok(())
    }

    /// Replace the walking pose gradually. The feet rise in sequence, the head
    /// clears the sill and the elbows solve against the handle, rail and stick.
    pub(super) fn board(
        &self,
        scene: &mut Scene,
        mount: Object3D,
        ride: super::super::flight::Ride,
        heading: f64,
    ) -> Result<(), String> {
        use super::super::flight::ramp;
        use crate::aviation::{pivot, seat, Part};
        use game_sim::mobpit::airfield::Kind;
        use Quaternion as Q;
        use Vector3 as V;
        let t = ride.progress;
        let path = ride.path();
        let climb = ramp(0.4, 0.85, t);
        let duck = path.duck();
        let turning = ramp(0., 0.17, t);
        let local = Q::from_rotation_y(path.yaw());
        let waist = self.rest.y * self.stature[1];
        let at = path.hips(waist);
        let root = scene.get_mut(mount).map_err(super::error)?;
        root.position = ride.rotation * (at - waist * V::Y);
        root.quaternion = Q::from_rotation_y(heading).slerp(ride.rotation * local, turning);
        root.matrix_world_needs_update = true;
        let hips = scene.get_mut(self.hips).map_err(super::error)?;
        hips.position = hips.position.lerp(self.rest, turning);
        hips.matrix_world_needs_update = true;
        let mut blend = |id, target: Q, amount: f64| -> Result<(), String> {
            let joint = scene.get_mut(id).map_err(super::error)?;
            joint.quaternion = joint.quaternion.slerp(target, amount);
            joint.matrix_world_needs_update = true;
            Ok(())
        };
        let pitch = f64::from(ride.pilot.pitch);
        let bank = f64::from(ride.pilot.bank);
        let start = ramp(0.72, 0.917, t) * ride.ignition.reach;
        let lean = 0.494 * duck + 0.035 * climb + start * 0.105;
        blend(self.hips, Q::IDENTITY, turning)?;
        for id in self.spine {
            blend(
                id,
                Q::from_rotation_x(lean / 3.) * Q::from_rotation_z(-0.034 * bank),
                turning,
            )?;
        }
        blend(self.neck, Q::from_rotation_x(-0.28 * duck), turning)?;
        blend(
            self.head,
            Q::from_rotation_x(0.22 * pitch + 0.26 * start)
                * Q::from_rotation_y(-0.24 * bank + 0.28 * start),
            turning,
        )?;
        let heli = ride.kind() == Kind::Helicopter;
        let pivot = pivot(ride.kind(), Part::Stick);
        let stick = Q::from_rotation_z(pitch * 0.76) * Q::from_rotation_x(bank * 0.42);
        let center = seat(ride.kind());
        for side in &self.sides {
            let s = side.sign;
            let stature = V::from_array(self.stature);
            let (sole, ankle_pitch) = path.sole(s);
            let foot = local.inverse() * (sole - at);
            let height = (self.rest + side.bind.socket + side.bind.thigh + side.bind.shin).y;
            let ankle = V::new(-foot.z, foot.y, foot.x) / stature + V::Y * height;
            let [hip, knee, shoe] = side.bind.solve(ankle, ankle_pitch, V::ZERO, Q::IDENTITY);
            blend(side.leg, hip, turning)?;
            blend(side.knee, knee, turning)?;
            blend(side.foot, shoe, turning)?;

            let panel = if heli && s > 0. {
                let pin = crate::aviation::pivot(ride.kind(), Part::Collective);
                pin + Q::from_rotation_z(crate::aviation::lever_angle(ride.pilot.power))
                    * (crate::aviation::collective() - pin)
            } else {
                pivot
                    + stick
                        * (center
                            + V::new(
                                if heli { 0.4 } else { 0.36 },
                                0.208,
                                if heli { 0. } else { -s * 0.17 },
                            )
                            - pivot)
            };
            // Lift the inboard hand clear of the yoke or collective
            // before turning the starter on the lower centre panel.
            let key = if s > 0. { start } else { 0. };
            let selector = crate::aviation::pivot(ride.kind(), Part::Starter);
            let panel =
                panel.lerp(selector, key) + V::new(-0.045, 0.115, -0.056) * (4. * key * (1. - key));
            let hand = local.inverse() * (path.hand(s, panel) - at);
            let desired = V::new(-hand.z, hand.y, hand.x) / stature;
            // Aim the palm along the grip and twist until the index finger
            // is above the little finger. Solve to the wrist rather than
            // extending the forearm through the control column.
            let power = heli && s > 0.;
            let palm = if power {
                V::new(-0.39, -0.74, 0.57)
            } else {
                V::new(-s * 0.48, 0.18, 0.86)
            };
            let direction = palm.lerp(V::new(0.25, -0.25, 0.94), key).normalize();
            let upright = if power { V::Z } else { V::Y };
            let thumb = upright.lerp(Q::from_rotation_z(ride.ignition.angle) * V::Y, key);
            let aim = Q::from_rotation_arc(side.knuckle.normalize(), direction);
            let across = aim * side.edge;
            let roll = (direction.dot(across.cross(thumb)))
                .atan2(across.dot(thumb) - direction.dot(across) * direction.dot(thumb));
            let grasp = Q::from_axis_angle(direction, roll) * aim;
            let shoulder = Q::from_rotation_x(-lean) * desired - side.socket;
            let clutch = ramp(0.07, 0.226, t);
            // Vesper's curled fingers enclose the axis of the handle
            // between the metacarpals and the pads of the middle joints.
            // Measure this in the palm frame so it rolls with the wrist
            // from a vertical cyclic to the horizontal collective.
            let across = (side.edge
                - side.knuckle.normalize() * side.edge.dot(side.knuckle.normalize()))
            .normalize();
            let axis = side.knuckle.normalize();
            let station = grasp * (axis * 0.071 + axis.cross(across) * (s * 0.034));
            let wrist = shoulder - (shoulder.normalize_or(V::Z) * 0.081).lerp(station, clutch);
            let (upper, fore) = bend(
                side.upper.length(),
                side.fore.length(),
                wrist,
                V::new(s * 0.71, -1., -0.1),
            );
            let arm = Q::from_rotation_arc(side.upper.normalize(), upper);
            let elbow = Q::from_rotation_arc(side.fore.normalize(), fore);
            let reach = ramp(0., if s < 0. { 0.114 } else { 0.325 }, t);
            blend(side.shoulder, Q::IDENTITY, reach)?;
            blend(side.arm, arm, reach)?;
            blend(side.elbow, arm.inverse() * elbow, reach)?;
            let wrist = Q::from_rotation_y(s * 0.14).slerp(elbow.inverse() * grasp, clutch);
            blend(side.hand, wrist, reach)?;
        }
        Ok(())
    }

    fn apply(&self, scene: &mut Scene, pose: &Uniforms) -> Result<(), String> {
        let [swim, dive, boat, skate] = pose[4].map(f64::from);
        let attack = pose[1][2] >= 0.;
        let travel = (swim + dive + boat + skate).min(1.);
        let weight = travel;
        if weight < 0.001 {
            return Ok(());
        }

        let stroke = f64::from(pose[5][0]);
        let moving = f64::from(pose[0][2]);
        let row = Rowing {
            phase: pose[5][2],
            effort: pose[5][3],
        };
        let row_pitch = 0.09 + 0.045 * f64::from(row.phase.sin() * row.effort);
        let swim_pitch = 0.94 + 0.40 * moving - 0.035 * stroke.sin();
        let pitch = swim * swim_pitch + dive * 1.40 + boat * row_pitch + skate * 0.17;
        let roll = stroke.sin() * (0.04 * (swim + dive) + 0.08 * skate * moving);
        let hips = scene.get_mut(self.hips).map_err(|e| e.to_string())?;
        let seat = Vector3::new(0., 0.08, 0.08);
        let surface = f64::from(pose[2][3]).clamp(0.85, 1.1) - 0.13 + 0.025 * stroke.cos();
        hips.position = hips.position * (1. - swim - dive - boat)
            + Vector3::Y * (surface * swim + 0.54 * dive - 0.035 * skate)
            + seat * boat;
        hips.quaternion = Quaternion::from_rotation_z(roll)
            * Quaternion::from_rotation_x(pitch)
            * hips.quaternion.slerp(Quaternion::IDENTITY, travel);
        hips.matrix_world_needs_update = true;

        let mut blend = |id, target: Quaternion, amount| -> Result<(), String> {
            let node = scene.get_mut(id).map_err(|e| e.to_string())?;
            node.quaternion = node.quaternion.slerp(target, amount);
            node.matrix_world_needs_update = true;
            Ok(())
        };
        // Keep the swimmer looking ahead. Hold a stable shoulder base so
        // the rower's hands can reach the same oars as the boat simulation.
        let lift = 0.45 * swim + 0.18 * dive + 0.08 * skate;
        for id in [self.neck, self.head] {
            blend(id, Quaternion::from_rotation_x(-lift / weight), weight)?;
        }
        if !attack {
            for id in self.spine {
                blend(id, Quaternion::IDENTITY, travel)?;
            }
        }

        for side in &self.sides {
            let s = side.sign;
            let cycle = stroke.sin() * s;
            let kick = 0.5 + 0.5 * (stroke - 1.28).sin();
            let push = cycle.max(0.) * moving;
            let lift = (-cycle).max(0.) * moving;
            // Positive flexion takes the thigh forward and bends the knee back.
            let hip = (swim * (0.12 + 0.50 * kick * (0.35 + 0.65 * moving))
                + dive * 0.19 * (stroke * 2.).sin() * s
                + boat * 1.86
                + skate * (0.24 + 0.18 * lift - 0.17 * push))
                / weight;
            let knee = (swim * (0.18 + 0.82 * kick * (0.42 + 0.58 * moving))
                + dive * (0.12 + 0.32 * ((stroke * 2. + 0.65).sin() * s).max(0.))
                + boat * 1.23
                + skate * (0.46 - 0.27 * push + 0.16 * lift))
                / weight;
            let spread = (swim * 0.33 * kick + skate * (0.05 + 0.36 * push)) / weight;
            blend(
                side.leg,
                Quaternion::from_rotation_z(s * spread) * Quaternion::from_rotation_x(-hip),
                weight,
            )?;
            blend(side.knee, Quaternion::from_rotation_x(knee), weight)?;
            blend(
                side.foot,
                Quaternion::from_rotation_x(
                    hip - knee + (0.55 * (swim + dive) - 0.17 * skate) / weight,
                ),
                weight,
            )?;

            if attack || travel < 0.001 {
                continue;
            }
            let pull = 0.5 + 0.5 * stroke.sin();
            let reach = 0.28 + 0.72 * moving;
            let upper = Vector3::new(s * (0.25 + 0.66 * pull), reach - pull, 0.38);
            let fore = Vector3::new(s * (0.08 - 0.60 * pull), reach, 0.14 + 0.66 * pull);
            let glide = Vector3::new(s * 0.78, -0.75, 0.10 + cycle * moving);
            let dive_arm = Vector3::new(s * (0.16 + 0.09 * cycle), 1., 0.22);
            let (a, b) = if boat > 0.001 {
                side.row(row, seat, row_pitch)
            } else {
                (Vector3::ZERO, Vector3::ZERO)
            };
            let aim = |v: Vector3, target: Vector3| {
                Quaternion::from_rotation_arc(
                    v.normalize(),
                    (target + dive_arm * dive + glide * skate).normalize_or(v.normalize()),
                )
            };
            let arm = aim(side.upper, upper * swim + a * boat);
            let elbow = aim(side.fore, fore * swim + b * boat);
            blend(side.shoulder, Quaternion::IDENTITY, travel)?;
            blend(side.arm, arm, travel)?;
            blend(side.elbow, arm.inverse() * elbow, travel)?;
            blend(side.hand, Quaternion::IDENTITY, travel)?;
        }
        Ok(())
    }
}

impl Side {
    // Resolve the two arm segments in torso space. A +90° yaw maps
    // Vesper's +Z to the bow, so the port (left) oar is on the boat's -Z.
    fn row(&self, row: Rowing, seat: Vector3, pitch: f64) -> (Vector3, Vector3) {
        let [x, y, z] = row.grip(-self.sign as f32).map(f64::from);
        let grip = Vector3::new(-z, y - 0.21, x);
        let reach = Quaternion::from_rotation_x(-pitch) * (grip - seat) - self.socket;
        let upper = self.upper.length();
        let fore = self.fore.length() + 0.07; // wrist to palm
        bend(
            upper,
            fore,
            reach,
            Vector3::new(0.72 * self.sign, -1., -0.08),
        )
    }
}
