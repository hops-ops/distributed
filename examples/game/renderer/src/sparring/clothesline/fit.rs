//! A shoulder swing fitted at the held frame, then eased in and out over
//! the pass. Solving afresh every frame would stick the arm to a falling
//! pedestrian and change direction when a button passes under the elbow.
use super::{sample, smooth, Bank, Body, Clothesline, Pose, Q, V};
use crate::{anatomy::Limb, sparring::outfit::Model};

/// Exposed skin and clothing after the wardrobe's rest-space shape keys.
#[derive(Default, Clone)]
pub(crate) struct Chest(Vec<V>);

impl Chest {
    pub(crate) fn add(&mut self, outfit: crate::wardrobe::Outfit, name: &str, points: &[[f32; 3]]) {
        use crate::physique::{amount, deltas, COUNT};
        use game_sim::vesper::{condition::TOP, FRAME};
        if outfit.wear_slot(name) != Some(TOP)
            && !name.starts_with("Body_")
            && !name.starts_with("Underlayer_")
        {
            return;
        }
        let frame = FRAME.read(outfit.look) as usize;
        let weights: [f64; COUNT] = std::array::from_fn(|i| amount(outfit.physique, i));
        for &[x, y, z] in points {
            if x.abs() > 0.23 || !(1.08..1.66).contains(&y) {
                continue;
            }
            let mut p = V::new(x.into(), y.into(), z.into());
            for (d, w) in deltas(p, frame).into_iter().zip(weights) {
                p += d * w;
            }
            self.0.push(p);
        }
    }
}

pub(in crate::sparring) struct Sweep {
    turn: Q,
    follow: f64,
}

impl Sweep {
    pub(in crate::sparring) fn fit(
        bank: &Bank,
        rigs: &[Body<'_>; 2],
        scales: [V; 2],
        run: Clothesline,
        Chest(mut surface): Chest,
    ) -> Self {
        let pair = sample(bank, rigs, run, f64::from(Clothesline::CONTACT));
        let [runner, target] = [0, 1].map(|i| Model::new(&rigs[i], &pair[i], scales[i]));
        let side = run.side();
        let arm = rigs[0].arm(&pair[0], usize::from(side < 0.));
        let (chest, facing) = rigs[1].torso(&pair[1]);
        let rest = rigs[1].rest + rigs[1].arms.chain[0][..3].iter().copied().sum::<V>();

        // In this narrow band the top follows the last spine joint. Work in
        // the runner's space, where an unscaled arm still sweeps a circle.
        surface.retain_mut(|p| {
            let exposed = if run.from_behind() {
                p.z < -0.005
            } else {
                p.z > 0.035
            };
            if !exposed || p.x.abs() > 0.185 {
                return false;
            }
            *p = runner.local(target.world(chest + facing * (*p - rest)));
            true
        });
        // Centre the contact over the sternum. A narrow runner reaches
        // it nearer the wrist, a broad one nearer the elbow.
        let goal = runner.local(target.world(chest + V::Y * 0.116));
        let span = (arm.elbow.x - arm.hand.x) * side;
        let along = (arm.elbow.x - goal.x) * side / span.max(0.04);
        let mid = arm.elbow.lerp(arm.hand, along.clamp(0., 1.2));
        let tilt = ((goal.y - mid.y) / (mid.x - arm.socket.x).abs().max(0.2)).clamp(-0.44, 0.44);
        let lift = Q::from_rotation_z(-side * tilt);
        // The inner forearm has a fixed collision radius. On a
        // narrower build there is less tissue outside it to compress.
        let compression = (0.007 + 0.04 * (scales[0].z - 1.).min(0.)).max(0.);
        let mut yaw = 0.;
        // First swing clears the garment. Refine once with the shorter
        // lateral reach of the rotated arm (notably thick hoods from behind).
        for _ in 0..2 {
            let turn = Q::from_rotation_y(-side * yaw) * lift;
            let elbow = arm.socket + turn * (arm.elbow - arm.socket);
            let span = turn * (arm.hand + arm.wrist * arm.grip - arm.elbow);
            let plane = span.with_z(0.);
            let mut delta = f64::NEG_INFINITY;
            let length2 = plane.length_squared().max(1e-8);
            for &p in &surface {
                let along = ((p - elbow).dot(plane) / length2).clamp(0., 1.);
                let axis = elbow + span * along;
                // Taper from elbow to wrist. Allow a few millimetres of
                // compression so a sparse shirt mesh still reads as contact.
                let radius = 0.046 - 0.013 * along;
                let depth = radius * radius - (p - axis).with_z(0.).length_squared();
                if depth > 0. {
                    let overlap = axis.z + depth.sqrt() - p.z - compression;
                    delta = delta.max(overlap.atan2((axis.x - arm.socket.x).abs()));
                }
            }
            if !delta.is_finite() {
                break;
            }
            yaw = (yaw + delta).clamp(-0.20, 0.60);
        }
        Self {
            turn: Q::from_rotation_y(-side * yaw) * lift,
            // A broad, short runner needs extra space on the way out.
            follow: 0.20 + 1.5 * (scales[0].x - scales[0].y).max(0.),
        }
    }

    pub(in crate::sparring) fn apply(
        &self,
        rig: &Body<'_>,
        pose: &mut Pose,
        run: Clothesline,
        age: f64,
    ) {
        let remaining = f64::from(Clothesline::RELEASE) - age;
        let weight = smooth((age - 3.) / 5.65) * smooth(remaining / 6.);
        if weight == 0. {
            return;
        }
        let hand = usize::from(run.side() < 0.);
        let arm = rig.arm(pose, hand);
        let q = &mut pose.frame.q[7 + 4 * hand..];
        // Carry the hand past the near elbow before bringing it forward
        // into the next running stride.
        let through = smooth((age - 11.) / 2.6) * smooth(remaining / 2.5);
        let arc = Q::from_rotation_y(-run.side() * self.follow * through);
        q[0] = arm.parent.inverse() * arc * Q::IDENTITY.slerp(self.turn, weight) * arm.arm;
        Limb::arm(rig.arms.upper[hand], rig.arms.fore[hand]).constrain(q);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        rig_fixture::{meshes, player},
        sparring::{clothesline::tests::continuous, spacing, tests::rig},
        wardrobe::Outfit,
    };
    use game_sim::{
        mobpit::{street::crowd::population, PitRoomContext, DEFAULT_SEED},
        vesper::{Kit, FRAME},
    };

    fn check_pass(
        bank: &Bank,
        rigs: &[Body<'_>; 2],
        scales: [V; 2],
        pass: Clothesline,
        top: &Chest,
    ) {
        let sweep = Sweep::fit(bank, rigs, scales, pass, top.clone());
        let hand = usize::from(pass.side() < 0.);
        let mut prev = sample(bank, rigs, pass, 0.);
        for tick in 1..=Clothesline::RELEASE * 8 {
            let t = f64::from(tick) / 8.;
            let mut pair = sample(bank, rigs, pass, t);
            sweep.apply(&rigs[0], &mut pair[0], pass, t);
            continuous(&pair[0], &prev[0], t);
            prev = pair;
            if !(8.0..=15.0).contains(&t) {
                continue;
            }
            let models = [0, 1].map(|i| Model::new(&rigs[i], &pair[i], scales[i]));
            let hull = |i: usize| {
                spacing::inner(&rigs[i], &pair[i]).map(|arm| {
                    arm.map(|part| spacing::Capsule {
                        a: models[i].world(part.a),
                        b: models[i].world(part.b),
                        ..part
                    })
                })
            };
            let strike = hull(0)[hand];
            let target = hull(1);
            for a in strike {
                for b in target.into_iter().flatten() {
                    let (u, v) = a.nearest(b);
                    let gap = a.point(u).distance(b.point(v)) - a.radius - b.radius;
                    assert!(gap >= -0.003, "{pass:?} {scales:?}: {gap} m at {t}");
                }
            }
            if tick != Clothesline::CONTACT * 8 {
                continue;
            }
            // At the held frame check the visible clothing independently
            // of the smaller anatomical clearance volumes above.
            let rest = rigs[1].rest + rigs[1].arms.chain[0][..3].iter().copied().sum::<V>();
            let (at, turn) = rigs[1].torso(&pair[1]);
            let gap = top
                .0
                .iter()
                .map(|v| {
                    let p = models[1].world(at + turn * (*v - rest));
                    let forearm = p.distance(strike[1].closest(p)) - 0.038 * scales[0].z;
                    let fist = p.distance(strike[2].closest(p)) - 0.032 * scales[0].z;
                    forearm.min(fist)
                })
                .fold(f64::INFINITY, f64::min);
            assert!(
                (-0.012..=0.012).contains(&gap),
                "{pass:?} {scales:?}: missed garment by {gap} m"
            );
        }
    }

    #[test]
    fn running_forearm_meets_the_dressed_chest_then_clears_the_near_elbow() {
        let bank =
            Bank::parse(include_bytes!("../../../vesper/motion/sparring/poses.bin").to_vec())
                .unwrap();
        let walkers = population(&PitRoomContext {
            seed: DEFAULT_SEED,
            x: 20,
            y: -60,
        });
        let names = ["kael", "lyra"];
        let bodies = names.map(player);
        for (index, name) in names.into_iter().enumerate() {
            let parts = meshes(name);
            let mut tops = Vec::new();
            for walker in walkers
                .iter()
                .filter(|w| FRAME.read(w.look) as usize == index)
            {
                let outfit = Outfit {
                    look: walker.look,
                    kit: Kit(walker.gear),
                    physique: walker.physique,
                    fine: false,
                    close: true,
                    stowed: false,
                };
                let mut top = Chest::default();
                for (part, points) in &parts {
                    if outfit.visible(part) {
                        top.add(outfit, part, points);
                    }
                }
                tops.push((V::from_array(outfit.scale()), top));
            }
            for (i, player) in names.into_iter().enumerate() {
                let rigs = [rig(player, &bodies[i]), rig(name, &bodies[index])];
                for (scale, top) in &tops {
                    for left in [true, false] {
                        let pass = Clothesline::new(1390, left).unwrap();
                        for run in [pass, pass.rear()] {
                            for build in [
                                V::ONE,
                                V::new(1.154, 1.088, 1.13),
                                V::new(0.8845, 0.934, 0.9025),
                                V::new(1.154, 0.934, 1.13),
                                V::new(0.8845, 1.088, 0.9025),
                            ] {
                                check_pass(&bank, &rigs, [build, *scale], run, top);
                            }
                        }
                    }
                }
            }
        }
    }
}
