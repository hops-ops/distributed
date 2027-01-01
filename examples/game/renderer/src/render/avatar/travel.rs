//! Travel overlays for Vesper's +Z-forward, Y-up skeleton. Every joint
//! touched here has a channel in Idle, Walk and Slash. The animation mixer
//! supplies a fresh local transform before each pass.
use crate::locomotion::{bend, Leg, Motion, Support};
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

/// How far an arm is on its way from hanging to straight ahead, 0 to 1, by how far it
/// points down (`Travel::sleeves`). Those are the two poses in which vesper/tee.mjs hangs
/// the T-shirt, the arm turning at an even pace between them.
pub(super) fn lifted(down: f32) -> f64 {
    ((f64::from(down).clamp(-1., 1.).acos() - 0.36) / 1.01).clamp(0., 1.)
}

pub(super) struct Travel {
    rest: Vector3,
    controls: [Object3D; NAMES.len()],
    pub(super) hips: Object3D,
    pub(super) spine: [Object3D; 3],
    pub(super) neck: Object3D,
    pub(super) head: Object3D,
    /// The left one and the right one. In every clip both look the same way.
    pub(super) eyes: [Object3D; 2],
    sides: [Side; 2],
    stature: [f64; 3],
    arm_clearance: f64,
    pub melee: crate::melee::Melee,
    pub support: Support,
    pub firearm: Option<crate::firearms::carry::Carry>,
    rig: crate::melee::Rig,
    sword_socket: Option<Object3D>,
    pub(super) visit: crate::greeting::Visit,
    pub(super) sidewalk: crate::sidewalk::Social,
    /// How talk and mood turn the head, nod it down and tilt it, in radians.
    pub(super) bearing: [f64; 3],
}

impl Travel {
    pub(super) fn feet(&self) -> [Object3D; 2] {
        [self.sides[0].foot, self.sides[1].foot]
    }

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
            eyes: [find("left_eye")?, find("right_eye")?],
            sides,
            stature: [1.; 3],
            arm_clearance: 0.,
            melee: Default::default(),
            support: Default::default(),
            firearm: None,
            visit: Default::default(),
            sidewalk: Default::default(),
            bearing: [0.; 3],
            rig,
            sword_socket: find(super::template::SWORD_SOCKET).ok(),
        })
    }

    /// Both eyes turn to one point, as far as `much`, unless it is far beside the face: then
    /// they go on looking where the clip has them look.
    pub(super) fn regard(
        &self,
        scene: &mut Scene,
        point: Vector3,
        much: f64,
    ) -> Result<(), String> {
        use super::super::flight::ramp;
        for id in self.eyes {
            let socket = scene.get(id).map_err(super::error)?.position;
            let (at, head) = super::dynamics::anchor(scene, self.head, None, socket)?;
            let way = (head.inverse() * (point - at)).normalize();
            // From 24 degrees beside it to 12.
            let much = much * ramp(0.914, 0.978, way.z);
            let eye = scene.get_mut(id).map_err(super::error)?;
            let target = Quaternion::from_rotation_arc(Vector3::Z, way);
            eye.quaternion = eye.quaternion.slerp(target, much);
            eye.matrix_world_needs_update = true;
        }
        Ok(())
    }

    pub(super) fn mount_sword(&self, scene: &mut Scene, practice: bool) -> Result<(), String> {
        let id = self.sword_socket.ok_or("missing sword socket")?;
        let (position, rotation) = if practice {
            crate::sparring::sword_mount(&self.rig)
        } else {
            (Vector3::ZERO, Quaternion::IDENTITY)
        };
        let socket = scene.get_mut(id).map_err(super::error)?;
        if socket.position != position || socket.quaternion != rotation {
            socket.position = position;
            socket.quaternion = rotation;
            socket.matrix_world_needs_update = true;
        }
        Ok(())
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

    /// Ground contacts at the heel and toe pivots of both posed feet, left first.
    pub(super) fn soles(&self, scene: &Scene, root: Object3D) -> Result<[[Vector3; 2]; 2], String> {
        let mut soles = [[Vector3::ZERO; 2]; 2];
        for (points, side) in soles.iter_mut().zip(&self.sides) {
            let bind = &side.bind;
            let height = (self.rest + bind.socket + bind.thigh + bind.shin).y;
            let size = bind.toe.length() / 0.145;
            let toe = self.controls[if side.sign < 0. { 17 } else { 21 }];
            points[0] = super::dynamics::anchor(
                scene,
                side.foot,
                Some(root),
                Vector3::new(0., -height, -0.074 * size),
            )?
            .0;
            points[1] = super::dynamics::anchor(
                scene,
                toe,
                Some(root),
                Vector3::new(0., -height, 0.197 * size) - bind.toe,
            )?
            .0;
        }
        Ok(soles)
    }

    pub(super) fn fabric_joints(&self) -> [Object3D; 5] {
        [
            self.hips,
            self.sides[0].elbow,
            self.sides[1].elbow,
            self.sides[0].foot,
            self.sides[1].foot,
        ]
    }

    /// What folds the sleeves, left arm first, in the frame of the rig at rest: where the
    /// forearm has gone from there, then how far the upper arm points down. Read it before
    /// the twist is spread, as the cloth at an elbow turns with all of it.
    pub(super) fn sleeves(&self, scene: &Scene) -> Result<[[f32; 4]; 2], String> {
        let turn = |id| {
            let node = scene.get(id).map_err(|e| e.to_string())?;
            Ok::<_, String>(node.quaternion)
        };
        let mut rows = [[0.; 4]; 2];
        for (row, side) in rows.iter_mut().zip(&self.sides) {
            let fore = side.fore.normalize();
            let bent = turn(side.elbow)? * fore - fore;
            let upper = turn(side.shoulder)? * turn(side.arm)? * side.upper.normalize();
            *row = [bent.x, bent.y, bent.z, -upper.y].map(|v| v as f32);
        }
        Ok(rows)
    }

    pub(super) fn free_hands(&self) -> bool {
        self.support.active() && !self.rig.sword && !self.rig.shield
    }

    pub(super) fn body(&self, scene: &Scene) -> Result<crate::sparring::Body<'_>, String> {
        Ok(crate::sparring::Body {
            rest: self.rest,
            arms: &self.rig,
            legs: [&self.sides[1].bind, &self.sides[0].bind],
            neck: scene.get(self.neck).map_err(super::error)?.position,
            head: scene.get(self.head).map_err(super::error)?.position,
        })
    }

    pub(super) fn place(
        &self,
        scene: &mut Scene,
        hips: Vector3,
        body: &Frame,
    ) -> Result<(), String> {
        scene.get_mut(self.hips).map_err(super::error)?.position = hips;
        for (id, q) in self.controls.into_iter().zip(body.q) {
            let node = scene.get_mut(id).map_err(super::error)?;
            node.quaternion = q;
            node.matrix_world_needs_update = true;
        }
        Ok(())
    }

    // Apply the same local limits after the last vehicle or prop IK pass.
    // Twist helpers are baked exactly once from the resulting controls.
    pub(super) fn constrain(&self, scene: &mut Scene) -> Result<(), String> {
        let hips = scene.get(self.hips).map_err(super::error)?.position;
        let mut frame = Frame {
            hips,
            q: [Quaternion::IDENTITY; NAMES.len()],
        };
        for (q, id) in frame.q.iter_mut().zip(self.controls) {
            *q = scene.get(id).map_err(super::error)?.quaternion;
        }
        crate::anatomy::constrain(
            &mut frame,
            &self.rig,
            [&self.sides[1].bind, &self.sides[0].bind],
        );
        self.place(scene, hips, &frame)
    }

    pub(super) fn animate(
        &mut self,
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
        let hips = scene.get(self.hips).map_err(super::error)?.position;
        let mut body = Frame {
            hips: (hips.lerp(gait.pelvis(self.rest), moving) - self.rest) / scale,
            q: [Quaternion::IDENTITY; NAMES.len()],
        };
        for (q, id) in body.q.iter_mut().zip(self.controls) {
            *q = scene.get(id).map_err(super::error)?.quaternion;
        }
        gait.carry(&mut body, moving * (1. - attack), self.free_hands());
        let authored = body;
        performance.compose(
            &mut body,
            &gait,
            moving,
            f64::from(pose[0][0] + pose[2][2]),
            attack,
            motion.attack_time.unwrap_or(0.),
        );
        // The action and guard take over the trunk before the grip solve.
        let load = self.support.balance(
            &mut body,
            (1. - attack.max(self.melee.brace())) * performance.ground_weight(),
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
        self.sidewalk.apply(&mut body);
        performance.react(&mut body);
        for (joint, share) in [(4, 0.4), (5, 0.6)] {
            let [turn, nod, tilt] = self.bearing.map(|angle| angle * share);
            body.q[joint] = Quaternion::from_rotation_y(turn)
                * Quaternion::from_rotation_x(nod)
                * Quaternion::from_rotation_z(tilt)
                * body.q[joint];
        }
        let mut hips = self.rest + body.hips * scale;
        hips += self.rig.meet(&self.melee, &mut body, hips);
        let mut planted = self.support.weight(moving.max(footwork.weight()).max(load))
            * performance.ground_weight();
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
            let steps = self.support.steps(
                self.sides.each_ref().map(|side| &side.bind),
                &gait,
                self.rest,
                Vector3::from_array(self.stature),
                moving,
            );
            let contacts = [0, 1].map(|i| {
                let side = &self.sides[i];
                let step = &steps[i];
                let flat = side.bind.rest_ankle(self.rest).y;
                let mut ankle = side.bind.ankle(step, flat);
                if self.support.active() {
                    ankle = side.bind.limit_reach(ankle, hips, body.q[0]);
                }
                let (mut ankle, pitch, weight) =
                    footwork.target(side.sign, self.rest, flat, ankle, step.pitch, step.weight);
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
        let before = body;
        let shift = performance.idle_gesture(&mut body) * scale;
        if shift.length_squared() > 1e-10 {
            // Shift through the pelvis but keep the same ankle and sole
            // transforms. Preserve knee bend and limb twist from the pose
            // the gait and floor IK already solved.
            for side in &self.sides {
                let start = if side.sign < 0. { 14 } else { 18 };
                crate::performance::keep_support(&mut body, &before, start, &side.bind, shift);
            }
            hips += shift;
        }
        self.visit.pose(
            crate::greeting::Stance {
                rig: &self.rig,
                legs: [&self.sides[1].bind, &self.sides[0].bind],
                rest: self.rest,
                stature: self.stature,
                heading: motion.heading,
            },
            surface,
            &mut body,
            &mut hips,
        );
        self.place(scene, hips, &body)?;
        // A broader torso need not stretch the head, hair or eye sockets.
        let [width, height, depth] = self.stature;
        scene.get_mut(self.head).map_err(super::error)?.scale =
            Vector3::new(width.powf(-0.66), height.powf(-0.55), depth.powf(-0.66));
        if performance.falling() < 0.5 {
            self.apply(scene, pose)?;
        }
        Ok(())
    }

    /// Replace the walking pose gradually. The feet rise in sequence, the head
    /// clears the sill and the elbows solve against the handle, rail and stick.
    pub(super) fn board_aircraft(
        &self,
        scene: &mut Scene,
        mount: Object3D,
        ride: super::super::flight::Ride,
        heading: f64,
    ) -> Result<(), String> {
        use super::super::flight::ramp;
        use crate::aviation::boarding::{Arm, Posture};
        use Quaternion as Q;
        use Vector3 as V;
        let t = ride.progress;
        let path = ride.path();
        let body = Posture::new(path, ride.pilot, ride.ignition, ride.stick);
        let turning = ramp(0., 0.131, t);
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
        blend(self.hips, Q::IDENTITY, turning)?;
        for id in self.spine {
            blend(id, body.spine, turning)?;
        }
        blend(self.neck, body.neck, turning)?;
        blend(self.head, body.gaze, turning)?;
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

            let arm = Arm {
                rig: &self.rig,
                side: s,
                knuckle: side.knuckle,
                edge: side.edge,
            };
            let [collar, upper, elbow, hand] = body.solve(&arm, at, stature);
            let reach = if s < 0. {
                ramp(0., 0.131, t)
            } else {
                ramp(0.041, 0.146, t)
            };
            blend(side.shoulder, collar, reach)?;
            blend(side.arm, upper, reach)?;
            blend(side.elbow, elbow, reach)?;
            blend(side.hand, hand, reach)?;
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

impl Travel {
    /// Solve hands on the turning bars and feet on the moving crank in
    /// Vesper's local +Z frame. Body measurements belong to the outfit.
    /// Dividing the contact targets by the model scale keeps different
    /// length limbs on the same footrests.
    pub(super) fn ride(
        &self,
        scene: &mut Scene,
        kind: game_sim::mobpit::street::Kind,
        ride: crate::traffic::Ride,
    ) -> Result<(), String> {
        use crate::traffic::{handles, seat};
        use game_sim::mobpit::street::Kind;
        let [width, height, depth] = self.stature;
        let frame = |x: f64, y: f64, z: f64| Vector3::new(-z / width, y / height, x / depth);
        let [x, y, _] = seat(kind).map(f64::from);
        let effort = f64::from(ride.effort);
        let phase = f64::from(ride.crank);
        let coast = ride.speed.abs() as f64;
        let roll = Quaternion::from_rotation_z(-f64::from(ride.lean));
        let board = kind == Kind::Skateboard;
        let blades = kind == Kind::Skates;
        let (seat, pitch, twist) = if board {
            (
                frame(0., 0.967 - 0.06 * phase.sin().abs() * effort, 0.),
                0.18,
                0.89,
            )
        } else if blades {
            (
                frame(
                    0.,
                    0.908 + 0.037 * (phase * 2.).sin() * effort,
                    0.091 * phase.sin() * effort,
                ),
                0.33,
                0.16 * phase.sin() * effort,
            )
        } else {
            (
                frame(x, y + 0.104, 0.),
                if kind == Kind::Moped { 0.102 } else { 0.371 },
                0.,
            )
        };
        let pitch = pitch - f64::from(ride.pitch);
        let upper = Quaternion::from_rotation_y(twist) * Quaternion::from_rotation_x(pitch);
        let hips = scene.get_mut(self.hips).map_err(super::error)?;
        hips.position = roll * seat;
        hips.quaternion = roll * upper;
        hips.matrix_world_needs_update = true;
        let mut joint = |id, q| -> Result<(), String> {
            let n = scene.get_mut(id).map_err(super::error)?;
            n.quaternion = q;
            n.matrix_world_needs_update = true;
            Ok(())
        };
        for id in self.spine {
            joint(id, Quaternion::IDENTITY)?;
        }
        joint(self.neck, Quaternion::from_rotation_x(-pitch * 0.46))?;
        joint(
            self.head,
            Quaternion::from_rotation_y(-twist * 0.94 + f64::from(ride.turn) * 0.43)
                * Quaternion::from_rotation_x(-pitch * 0.37),
        )?;
        for side in &self.sides {
            let right = -side.sign;
            let flat = (self.rest + side.bind.socket + side.bind.thigh + side.bind.shin).y;
            let lift = flat * height;
            let foot = match kind {
                Kind::Bicycle => frame(
                    -0.098 + right * 0.149 * phase.sin(),
                    0.313 + lift + right * 0.149 * phase.cos(),
                    right * 0.157,
                ),
                Kind::Motorcycle | Kind::Moped => {
                    let stopped = if right < 0. {
                        (1. - coast).clamp(0., 1.)
                    } else {
                        0.
                    };
                    frame(
                        0.011 - stopped * 0.14,
                        0.291 * (1. - stopped) + lift,
                        right * (0.213 + 0.1 * stopped),
                    )
                }
                Kind::Skateboard => {
                    let push = if right > 0. { effort } else { 0. };
                    frame(
                        -right * 0.188 - 0.331 * phase.sin() * push,
                        lift + 0.113 + (phase.cos() * 0.133 - 0.028).max(-0.109) * push,
                        0.18 * push,
                    )
                }
                Kind::Skates => {
                    let [x, y, z] = ride.stride(right as f32).map(f64::from);
                    frame(x - 0.066, y + lift + 0.113, z + right * 0.119)
                }
                _ => return Ok(()),
            };
            // The boot on a deck follows the wood. A pushing foot and
            // both skates are planted independently of the rider's lean.
            let contact_roll = if board {
                let planted = if right > 0. { 1. - effort } else { 1. };
                Quaternion::from_rotation_z(-f64::from(ride.deck_roll()) * planted)
            } else {
                Quaternion::IDENTITY
            };
            let [thigh, shin, ankle] = if board || blades {
                let pivot = frame(0., 0.066, 0.);
                side.bind.solve(
                    pivot + contact_roll * (foot - pivot),
                    0.,
                    roll * seat,
                    roll * upper,
                )
            } else {
                side.bind.solve(foot, 0., seat, upper)
            };
            joint(side.leg, thigh)?;
            joint(side.knee, shin)?;
            joint(
                side.foot,
                if board {
                    ankle * contact_roll * Quaternion::from_rotation_y(0.87)
                } else {
                    ankle
                },
            )?;
            let target = if blades {
                frame(
                    -0.151 + 0.379 * phase.sin() * right * effort,
                    0.975 + 0.14 * (phase * 2.).cos() * effort,
                    0.457 * right,
                )
            } else if board {
                frame(
                    -right * 0.486,
                    1.075 + 0.13 * right * phase.cos() * effort,
                    0.144 * right - 0.16,
                )
            } else {
                let [x, y, z] = handles(kind).map(f64::from);
                let front = kind.chassis().axles as f64 * 0.5;
                let (s, c) = (ride.turn as f64).sin_cos();
                frame(
                    front + c * (x - front - 0.017) + s * z * right,
                    y + 0.024,
                    c * z * right - s * (x - front),
                )
            };
            let reach = upper.inverse() * (target - seat) - side.socket;
            let (u, f) = bend(
                side.upper.length(),
                side.fore.length() + 0.072,
                reach,
                Vector3::new(side.sign * 0.64, -1., -0.3),
            );
            let arm = Quaternion::from_rotation_arc(side.upper.normalize(), u);
            let fore = Quaternion::from_rotation_arc(side.fore.normalize(), f);
            joint(side.shoulder, Quaternion::IDENTITY)?;
            joint(side.arm, arm)?;
            joint(side.elbow, arm.inverse() * fore)?;
            joint(side.hand, Quaternion::IDENTITY)?;
        }
        Ok(())
    }
}

impl Travel {
    /// Solve the arms and legs in the tilted chassis frame. A boot can
    /// stay on the road while the pelvis crosses the sill. The inner hand
    /// follows the wheel and the outer hand follows the actual door handle.
    pub(super) fn board(
        &self,
        scene: &mut Scene,
        kind: game_sim::mobpit::street::Kind,
        ride: crate::traffic::Ride,
        path: crate::traffic::boarding::Passage,
    ) -> Result<(), String> {
        use crate::traffic::boarding::ease;
        use game_sim::mobpit::street::Kind;
        let t = path.t;
        let cab = kind.enclosed();
        let truck = kind == Kind::Truck;
        let blend = if cab { 1. } else { 1. - ease(0.683, 0.999, t) };
        if blend < 0.001 {
            return Ok(());
        }
        let [width, height, depth] = self.stature;
        let frame = |[x, y, z]: [f64; 3]| Vector3::new(-z / width, y / height, x / depth);
        let door = f64::from(path.door.side());
        let (origin, yaw, pitch) = path.pelvis(kind, height);
        let hip = frame(origin);
        let seated = if cab { ease(0.69, 0.97, t) } else { 0. };
        let pitch = pitch + f64::from(ride.brace) * seated;
        let sway = if path.pulled {
            0.24 * door * (t * std::f64::consts::PI).sin()
        } else {
            -f64::from(ride.lean) * 1.43 * seated
        };
        let shoulder = Quaternion::from_rotation_y(yaw)
            * Quaternion::from_rotation_x(pitch)
            * Quaternion::from_rotation_z(sway);
        let hips = scene.get_mut(self.hips).map_err(super::error)?;
        hips.position = hips.position.lerp(hip, blend);
        hips.quaternion = hips.quaternion.slerp(shoulder, blend);
        hips.matrix_world_needs_update = true;
        let mut pose = |id, q| -> Result<(), String> {
            let n = scene.get_mut(id).map_err(super::error)?;
            n.quaternion = n.quaternion.slerp(q, blend);
            n.matrix_world_needs_update = true;
            Ok(())
        };
        for bone in self.spine {
            pose(bone, Quaternion::IDENTITY)?;
        }
        pose(
            self.neck,
            Quaternion::from_rotation_x(-0.31 * pitch) * Quaternion::from_rotation_z(-0.47 * sway),
        )?;
        let glance = if path.seat.passenger() {
            let look = if path.seat.right() { 1. } else { -1. };
            look * 0.137
        } else {
            0.24 * f64::from(ride.turn)
        };
        pose(
            self.head,
            Quaternion::from_rotation_y(
                -0.47 * yaw + glance * ease(0.68, 1., t)
                    - door * 0.32 * ease(0.04, 0.25, t) * (1. - ease(0.42, 0.67, t)),
            ) * Quaternion::from_rotation_x(-pitch * 0.521),
        )?;
        let chair = path.chair(kind);
        let stand = matches!(kind, Kind::Skateboard | Kind::Skates);
        for side in &self.sides {
            let right = -side.sign;
            let outer = right * door > 0.;
            let lift = (self.rest + side.bind.socket + side.bind.thigh + side.bind.shin).y * height;
            let step = if outer {
                ease(0.095, 0.33, t)
            } else {
                ease(0., 0.19, t)
            };
            let at = if cab {
                if truck {
                    1.305
                } else if path.door.rear() {
                    -1.286
                } else {
                    -0.299
                }
            } else {
                -0.21
            };
            let at_side = if cab {
                1.423
            } else if stand {
                0.314
            } else {
                0.454
            };
            let outside = frame([
                path.along + (at - path.along) * step + 0.125 * right * door,
                lift + 0.081 * (std::f64::consts::PI * step).sin(),
                path.right + (at_side * door - path.right) * step + right * 0.119,
            ]);
            let transfer = if outer {
                if cab {
                    ease(0.574, 0.823, t)
                } else {
                    ease(0.32, 0.683, t)
                }
            } else {
                ease(0.291, 0.586, t)
            };
            let crossing = (std::f64::consts::PI * transfer).sin();
            let mut ankle = if cab {
                let base = if truck { 0.932 } else { 0.352 };
                let leg = if path.seat.rear() { 0.467 } else { 0.521 };
                let well = frame([chair[0] + leg, base + lift, chair[2] + right * 0.138]);
                let mut toe = outside.lerp(well, transfer);
                if truck && !outer {
                    let tread = frame([1.094, 0.431 + lift, door * 0.946]);
                    toe = outside
                        .lerp(tread, ease(0.17, 0.363, t))
                        .lerp(well, ease(0.416, 0.667, t));
                }
                toe + Vector3::Y * (if truck { 0.188 } else { 0.237 } * crossing / height)
            } else {
                let saddle = frame([
                    -0.022,
                    if stand { 0.106 + lift } else { 0.298 + lift },
                    right * 0.174,
                ]);
                let over = if stand {
                    0.094
                } else if outer {
                    0.175
                } else {
                    0.702
                };
                outside.lerp(saddle, transfer) + frame([-0.291 * crossing, over * crossing, 0.])
            };
            // A person pulled out plants the outer boot first to catch
            // their balance. The opposite arm takes the weight on the frame.
            if path.pulled && outer {
                ankle += frame([-0.162, 0., door * 0.071]) * (1. - ease(0.12, 0.39, t));
            }
            let [thigh, shin, foot] = side.bind.solve(ankle, -0.185 * crossing, hip, shoulder);
            pose(side.leg, thigh)?;
            pose(side.knee, shin)?;
            pose(side.foot, foot * Quaternion::from_rotation_y(yaw * 0.72))?;

            let rest = hip + frame([0.084, -0.083, 0.306 * right]);
            let lap = if cab && !path.seat.passenger() {
                let mut wheel = if truck {
                    [2.22, 1.461, -0.39]
                } else {
                    [0.558, 0.874, -0.361]
                };
                let radius = if truck { 0.173 } else { 0.158 };
                let grip = 1.134 * right - (f64::from(ride.turn) * 7.4).clamp(-0.827, 0.827);
                let (s, c) = grip.sin_cos();
                wheel[0] += 0.17 * radius * c - 0.051;
                wheel[1] += radius * c;
                wheel[2] += radius * s;
                frame(wheel)
            } else if cab {
                frame([chair[0] + 0.281, chair[1] + 0.176, chair[2] + 0.117 * right])
            } else if stand {
                hip + frame([-right * 0.196, 0.137, 0.389 * right])
            } else {
                let [x, y, z] = crate::traffic::handles(kind).map(f64::from);
                frame([x, y + 0.02, right * z])
            };
            let mut target = rest.lerp(lap, ease(0.271, 0.763, t));
            if outer && cab {
                let outside_pull = ease(0.031, 0.182, t) * (1. - ease(0.354, 0.504, t));
                let inner_pull = ease(0.553, 0.697, t) * (1. - ease(0.933, 1., t));
                target = target
                    .lerp(frame(path.handle(kind, false)), outside_pull)
                    .lerp(frame(path.handle(kind, true)), inner_pull);
            }
            if path.pulled {
                target = target.lerp(
                    hip + frame([0.262, 0.389, 0.442 * right]),
                    ease(0., 0.16, t) * (1. - ease(0.35, 0.734, t)),
                );
            }
            let reach = shoulder.inverse() * (target - hip) - side.socket;
            let (u, f) = bend(
                side.upper.length(),
                side.fore.length() + 0.077,
                reach,
                Vector3::new(side.sign * 0.71, -1., -0.42),
            );
            let arm = Quaternion::from_rotation_arc(side.upper.normalize(), u);
            let fore = Quaternion::from_rotation_arc(side.fore.normalize(), f);
            pose(side.shoulder, Quaternion::IDENTITY)?;
            pose(side.arm, arm)?;
            pose(side.elbow, arm.inverse() * fore)?;
            pose(side.hand, Quaternion::IDENTITY)?;
        }
        Ok(())
    }
}

impl Travel {
    /// Plant the feet, put the outside hand on the latch, then engage
    /// both hands as the rider crosses the sill. Shift back onto the
    /// rear leg before letting go.
    pub(super) fn pull(
        &self,
        scene: &mut Scene,
        reach: crate::traffic::boarding::Reach,
    ) -> Result<(), String> {
        use crate::traffic::boarding::ease;
        let t = reach.t;
        let weight = ease(0.035, 0.18, t) * (1. - ease(0.92, 1., t));
        let lean = ease(0.44, 0.69, t) * (1. - ease(0.76, 1., t));
        let tug = ease(0.042, 0.264, t) * (1. - ease(0.37, 0.59, t));
        let bend_angle = 0.13 + 0.451 * lean - 0.35 * tug;
        let [w, h, d] = self.stature;
        let [x, y, z] = reach.point;
        let hip = self.rest
            + Vector3::new(
                reach.side * (0.18 * tug - 0.081 * lean),
                -0.102 - 0.04 * tug,
                0.091 * lean - 0.173 * tug,
            );
        let q = Quaternion::from_rotation_x(bend_angle)
            * Quaternion::from_rotation_y(-0.21 * reach.side * tug);
        let hips = scene.get_mut(self.hips).map_err(super::error)?;
        hips.position = hips.position.lerp(hip, weight);
        let mut pose = |id, turn| -> Result<(), String> {
            let node = scene.get_mut(id).map_err(super::error)?;
            node.quaternion = node.quaternion.slerp(turn, weight);
            node.matrix_world_needs_update = true;
            Ok(())
        };
        pose(self.hips, q)?;
        for joint in self.spine {
            pose(joint, Quaternion::IDENTITY)?;
        }
        pose(self.neck, Quaternion::from_rotation_x(-0.27 * bend_angle))?;
        pose(
            self.head,
            Quaternion::from_rotation_x(0.12 - 0.62 * bend_angle),
        )?;
        for side in &self.sides {
            let back = side.sign * reach.side;
            let ankle = self.rest
                + side.bind.socket
                + side.bind.thigh
                + side.bind.shin
                + Vector3::new(side.sign * 0.116, 0., -back * (0.131 + 0.077 * tug));
            let [leg, knee, foot] = side.bind.solve(ankle, 0., hip, q);
            pose(side.leg, leg)?;
            pose(side.knee, knee)?;
            pose(side.foot, foot)?;
            let target = Vector3::new(x / w + side.sign * 0.14, y / h, (z / d).max(0.151));
            let brace = hip + Vector3::new(side.sign * 0.349, 0.118, 0.244);
            let hand = if back < 0. {
                target
            } else {
                target.lerp(brace, ease(0.68, 0.832, t))
            };
            let (a, b) = bend(
                side.upper.length(),
                side.fore.length() + 0.075,
                q.inverse() * (hand - hip) - side.socket,
                Vector3::new(side.sign * 0.98, -1., -0.21),
            );
            let upper = Quaternion::from_rotation_arc(side.upper.normalize(), a);
            let forearm = Quaternion::from_rotation_arc(side.fore.normalize(), b);
            pose(side.shoulder, Quaternion::IDENTITY)?;
            pose(side.arm, upper)?;
            pose(side.elbow, upper.inverse() * forearm)?;
            pose(side.hand, Quaternion::IDENTITY)?;
        }
        Ok(())
    }
}
