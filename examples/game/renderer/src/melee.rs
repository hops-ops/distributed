//! Visual sword work in the rig's +Z-forward frame. Combat outcomes and
//! combo stages arrive from the room. No local timer grants a hit or a save.
use crate::locomotion::{bend, smooth, Motion};
use crate::motion_bank::Frame;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};
use std::cell::Cell;

#[derive(Default)]
pub struct Action {
    pub combo: u8,
    pub defense: u8,
    pub dashing: bool,
    pub direction: f64,
    pub strike: bool,
    pub on_foot: bool,
}

/// Something solid that ends a strike, in the frame of the rig.
#[derive(Clone, Copy, Debug)]
pub struct Solid {
    pub at: V,
    /// Out of its surface.
    pub normal: V,
    /// An edge bites into wood. Stone throws it back.
    pub wood: bool,
}

/// When a strike lands, in seconds from its start.
pub fn lands(cut: u8, sword: bool) -> f64 {
    match (sword, cut) {
        (false, _) => 0.125,
        (_, 2) => 0.126,
        (_, 3) => 0.15,
        _ => 0.118,
    }
}

/// What a solid thing does to a strike that is this old.
struct Stop {
    /// How old the strike is in its motion: it gets no further.
    time: f64,
    /// Seconds since it landed. Negative before.
    since: f64,
    /// How much of the arm the solid thing has.
    touch: f64,
    /// How far it is thrown back, from 0 to 1.
    back: f64,
    /// How much of the arm is free again.
    free: f64,
}

impl Solid {
    fn stop(&self, elapsed: f64, at: f64) -> Stop {
        let since = elapsed - at;
        let stuck = if self.wood { 0.105 } else { 0.06 };
        Stop {
            time: elapsed.min(at),
            since,
            touch: smooth(since / 0.06 + 1.),
            back: smooth((since - stuck) / 0.11),
            free: smooth((since - stuck - 0.07) / 0.2),
        }
    }
}

#[derive(Clone, Copy)]
struct WeaponGrip {
    rotation: Q,
    along: f64,
    wrist: V,
    lean: V,
}

struct SwordContact {
    parent: Q,
    socket: V,
    upper: Q,
    forearm: Q,
    hand: Q,
    target: V,
    grip: Q,
    along: f64,
    weight: f64,
}

struct GripFit {
    cost: f64,
    joints: [Q; 3],
    lean: V,
    wrist: V,
    rotation: Q,
    miss: f64,
    penetration: f64,
    along: f64,
}

#[derive(Default)]
pub struct Melee {
    /// What the strike meets, for as long as the player stays at it.
    pub solid: Option<Solid>,
    weapon_grip: Cell<Option<WeaponGrip>>,
    free_grip: Cell<Option<Q>>,
    dt: f64,
    cut: u8,
    defense: u8,
    ready: f64,
    since_cut: f64,
    lead: u8,
    stance: f64,
    fists: f64,
    guard: f64,
    contact: Option<(u8, f64)>,
    dash: Option<(f64, f64)>,
    dashing: bool,
}

impl Melee {
    pub fn advance(&mut self, action: Action, dt: f64) {
        if !action.on_foot {
            *self = Self::default();
            return;
        }
        self.dt = dt;
        if action.strike {
            // What was thrown back does not go on from where it would have ended.
            let through = self.since_cut < 0.56 && self.solid.is_none();
            self.lead = if through { self.cut } else { 0 };
            self.solid = None;
            self.weapon_grip.set(None);
            self.since_cut = 0.;
            self.cut = action.combo.clamp(1, 3);
        } else {
            self.since_cut += dt;
        }
        if action.defense != self.defense && (3..=5).contains(&action.defense) {
            self.contact = Some((action.defense, 0.));
        } else if let Some((kind, t)) = self.contact {
            self.contact = (t + dt < 0.32).then_some((kind, t + dt));
        }
        self.defense = action.defense;
        if action.dashing && !self.dashing {
            self.dash = Some((action.direction, 0.));
        } else if let Some((direction, t)) = self.dash {
            self.dash = (t + dt < 0.56).then_some((direction, t + dt));
        }
        self.dashing = action.dashing;
        let guard = self.guarding();
        self.guard +=
            (f64::from(guard) - self.guard) * (1. - (-dt * if guard { 34. } else { 17. }).exp());
        self.ready = if guard || action.strike || action.dashing {
            1.
        } else {
            (self.ready - dt / 2.1).max(0.)
        };
        self.stance += (smooth(self.ready / 0.32) - self.stance) * (1. - (-dt * 18.).exp());
    }

    /// This pose has no defense value. Locomotion still owns the feet.
    #[cfg(target_arch = "wasm32")]
    pub fn square_up(&mut self, ready: bool, dt: f64) -> f64 {
        self.fists +=
            (f64::from(ready) - self.fists) * (1. - (-dt * if ready { 22. } else { 12. }).exp());
        self.fists
    }

    pub fn cut(&self) -> u8 {
        self.cut.max(1)
    }

    /// Retiming the studio's jab, cross and rising uppercut into three
    /// independent command windows makes any single strike return to guard.
    pub fn punch_time(&self, elapsed: f64) -> f64 {
        let (load, strike, finish) = match self.cut() {
            2 => (0.60, 0.80, 1.03),
            3 => (1.49, 1.80, 2.10),
            _ => (0.23, 0.43, 0.60),
        };
        let at = lands(self.cut(), false);
        if elapsed <= at {
            load + (strike - load) * (elapsed / at)
        } else {
            // A fist rests on a wall for a moment.
            let rest = if self.solid.is_some() { 0.06 } else { 0. };
            let since = (elapsed - at - rest).max(0.);
            strike + (finish - strike) * (since / 0.19).min(1.)
        }
    }

    pub fn guarding(&self) -> bool {
        (1..=4).contains(&self.defense)
    }

    /// Whether the figure can stay as it is: in a guard that is held, or out of the
    /// stance that a fight leaves it in for a while.
    pub fn settled(&self) -> bool {
        self.guarding() || self.ready == 0.
    }

    pub fn evading(&self) -> bool {
        self.dash.is_some()
    }

    pub fn brace(&self) -> f64 {
        self.guard
    }

    pub fn contact(&self) -> Option<(u8, f64)> {
        self.contact
    }
}

// Align both axes so the edge of a sword or face of a strapped shield
// retains its roll around the arm. A direction alone leaves that ambiguous.
pub(crate) fn align(a: V, b: V, aim: V, up: V) -> Q {
    let axis = aim.normalize();
    let swing = Q::from_rotation_arc(a.normalize(), axis);
    let plane = |v: V| (v - axis * v.dot(axis)).normalize_or(V::Y);
    let x = plane(swing * b);
    let y = plane(up);
    let twist = axis.dot(x.cross(y)).atan2(x.dot(y));
    Q::from_axis_angle(axis, twist) * swing
}

pub struct Rig {
    /// From the hips up the spine to each arm, joint by joint.
    pub chain: [[V; 5]; 2],
    pub upper: [V; 2],
    pub fore: [V; 2],
    pub knuckle: V,
    pub blade: V,
    pub shield: bool,
    pub sword: bool,
}

#[derive(Clone, Copy)]
struct Key {
    // Pelvis and chest yaw, forward lean, shoulder roll in degrees.
    turn: [f64; 4],
    offset: [f64; 3],
    // Model-space directions for the sword arm and the grip frame.
    arm: [f64; 3],
    fore: [f64; 3],
    edge: [f64; 3],
    fist: [f64; 3],
    // Elbow withdraws during a cut, covers the center during a guard.
    cover: f64,
}

const READY: Key = Key {
    turn: [-10., -16., 8., 1.],
    offset: [0., -0.085, -0.015],
    arm: [-0.5, -0.9, 0.46],
    fore: [0.35, 0.22, 1.],
    edge: [0.24, 0.58, 1.],
    fist: [0., -0.45, 1.],
    cover: 0.25,
};
const BOXER: Key = Key {
    turn: [-10., -16., 10., 2.],
    offset: [0., -0.10, 0.012],
    arm: [-0.2, -0.81, 0.61],
    fore: [0.28, 0.89, 0.47],
    edge: [0.92, 0.28, -0.38],
    fist: [0.28, 0.89, 0.47],
    cover: 0.84,
};
const LOW: Key = Key {
    turn: [-21., -40., 13., 8.],
    offset: [-0.065, -0.145, -0.055],
    arm: [-0.69, -0.9, -0.28],
    fore: [-0.2, -0.36, 1.],
    edge: [-1., -0.54, 0.35],
    fist: [0.2, -0.8, 0.5],
    cover: 0.5,
};
const RISE: Key = Key {
    turn: [6., 12., 9., 4.],
    offset: [0., -0.12, 0.05],
    arm: [-0.22, -0.47, 1.],
    fore: [0.1, -0.15, 1.],
    edge: [-0.08, -0.17, 1.],
    fist: [0.52, -1., 0.1],
    cover: 0.,
};
const HIGH_LEFT: Key = Key {
    turn: [16., 34., 6., -5.],
    offset: [0.052, -0.09, 0.058],
    arm: [0.23, -0.2, 1.],
    fore: [0.82, 0.55, 0.74],
    edge: [0.69, 1., 0.14],
    fist: [0.2, -0.62, 1.],
    cover: 0.,
};
const CROSS: Key = Key {
    turn: [1., 6., 13., -3.],
    offset: [0., -0.13, 0.061],
    arm: [-0.33, -0.23, 1.],
    fore: [0.22, 0.18, 1.],
    edge: [0.05, 0.1, 1.],
    fist: [-0.51, -1., 0.24],
    cover: 0.,
};
const WIDE: Key = Key {
    turn: [-18., -37., 10., 7.],
    offset: [-0.052, -0.12, 0.03],
    arm: [-0.94, -0.48, 0.44],
    fore: [-0.58, 0.28, 1.],
    edge: [-1., -0.18, 0.25],
    fist: [-0.22, -0.84, 0.4],
    cover: 0.5,
};
const CROWN: Key = Key {
    turn: [-12., -25., -7., -7.],
    offset: [-0.033, -0.07, -0.06],
    arm: [-0.45, 0.57, 1.],
    fore: [0.5, 1., 0.01],
    edge: [-0.12, 0.94, -0.64],
    fist: [0., 0.8, 1.],
    cover: 0.14,
};
const CHOP: Key = Key {
    turn: [12., 19., 15., 2.],
    offset: [0.03, -0.143, 0.105],
    arm: [-0.18, 0.03, 1.],
    fore: [0.13, 0.42, 1.],
    edge: [0.05, 0.58, 1.],
    fist: [0., -0.76, 1.],
    cover: 0.,
};
const FINISH: Key = Key {
    turn: [16., 29., 22., 4.],
    offset: [0.05, -0.186, 0.122],
    arm: [0.02, -0.54, 1.],
    fore: [0.21, -0.18, 1.],
    edge: [0.23, -0.58, 1.],
    fist: [0., -1., 0.19],
    cover: 0.,
};

fn orient(yaw: f64, pitch: f64, roll: f64) -> Q {
    Q::from_rotation_y(yaw.to_radians())
        * Q::from_rotation_x(pitch.to_radians())
        * Q::from_rotation_z(roll.to_radians())
}

struct Upper {
    hips: V,
    q: [Q; 14],
}

impl Upper {
    fn blend(&mut self, other: Self, weight: f64) {
        self.hips = self.hips.lerp(other.hips, weight);
        for (q, target) in self.q.iter_mut().zip(other.q) {
            *q = q.slerp(target, weight);
        }
    }
}

impl Rig {
    fn pose(&self, key: Key) -> Upper {
        let mut q = [Q::IDENTITY; 14];
        let [pelvis, yaw, pitch, roll] = key.turn;
        q[0] = orient(pelvis, pitch * 0.32, roll * 0.35);
        let chest = orient(yaw, pitch, roll);
        let head = orient(yaw * 0.18, 4., roll * 0.23);
        let spine = Q::IDENTITY.slerp(q[0].inverse() * chest, 1. / 3.);
        q[1..4].fill(spine);
        q[4..6].fill(Q::IDENTITY.slerp(chest.inverse() * head, 0.5));
        let c = key.cover;
        for i in 0..2 {
            let base = 6 + i * 4;
            let (arm, fore) = if i == 0 {
                (V::from(key.arm), V::from(key.fore))
            } else if self.shield {
                (
                    V::new(0.69 - c * 0.54, -1. + c * 0.56, -0.3 + c * 1.3),
                    V::new(0.18 - c * 1.18, 0.36, 1. - c * 0.98),
                )
            } else {
                (
                    V::new(0.88 - c * 0.3, -1., -0.47 + c * 0.85),
                    V::new(-0.22 - c * 0.36, 0.16 + c * 0.82, 1. - c * 0.64),
                )
            };
            let shoulder = if i == 0 {
                orient(11., 0., -6.)
            } else {
                orient(9. - 26. * c, 0., 6. * c)
            };
            let a = align(self.upper[i], self.fore[i], arm, fore);
            let b = if i == 1 && self.shield {
                // The shield normal is perpendicular to the forearm and
                // upper arm in bind space. Roll it toward the incoming blow.
                let normal = self.fore[i].cross(self.upper[i]);
                align(
                    self.fore[i],
                    normal,
                    fore,
                    V::new(1. - 0.88 * c, 0.07, 0.22 + c),
                )
            } else {
                align(self.fore[i], self.upper[i], fore, arm)
            };
            q[base] = shoulder;
            q[base + 1] = (chest * shoulder).inverse() * a;
            q[base + 2] = a.inverse() * b;
            if i == 0 {
                q[base + 3] = b.inverse()
                    * align(
                        self.blade,
                        self.knuckle,
                        V::from(key.edge),
                        V::from(key.fist),
                    );
            }
        }
        Upper {
            hips: V::from(key.offset),
            q,
        }
    }

    fn guard(&self, melee: &Melee) -> Upper {
        let mut guard = if self.shield {
            self.pose(Key {
                turn: [-20., -27., 12., 2.],
                offset: [0.03, -0.145, 0.04],
                arm: [-0.81, -0.54, -0.21],
                fore: [0.16, 0.3, 1.],
                edge: [-0.15, 1., 0.28],
                cover: 1.,
                ..READY
            })
        } else if !self.sword {
            self.pose(Key {
                turn: [-6., -9., 16., 0.],
                arm: [-0.06, -0.59, 0.83],
                fore: [0.45, 1., 0.16],
                fist: [0.45, 1., 0.16],
                cover: 1.,
                ..BOXER
            })
        } else {
            self.pose(Key {
                turn: [10., 19., 9., -4.],
                offset: [-0.02, -0.12, 0.015],
                arm: [-0.54, -0.61, 0.78],
                fore: [0.17, 0.56, 1.],
                edge: [0.97, 0.65, 0.08],
                fist: [-0.42, -0.45, 1.],
                cover: 0.8,
            })
        };
        if let Some((kind @ (3 | 4), t)) = melee.contact {
            let parry = kind == 4;
            let recoil = smooth(t / 0.048) * smooth((0.18 - t) / 0.132);
            guard.hips += V::new(0., -0.035, -0.055) * recoil;
            guard.q[1] = Q::from_rotation_x(-0.22 * recoil) * guard.q[1];
            if parry {
                // Throw the incoming weapon out of line, then reset.
                let beat = smooth((t - 0.025) / 0.095) * smooth((0.30 - t) / 0.18);
                let index = if self.shield { 11 } else { 7 };
                guard.q[index] = orient(if self.shield { 33. } else { -46. }, -15., 0.)
                    .slerp(Q::IDENTITY, 1. - beat)
                    * guard.q[index];
                guard.hips.z += 0.08 * beat;
            }
        }
        guard
    }

    fn cut(&self, n: u8, time: f64) -> Upper {
        let (wind, strike, follow) = match n {
            2 => (HIGH_LEFT, CROSS, WIDE),
            3 => (CROWN, CHOP, FINISH),
            _ => (LOW, RISE, HIGH_LEFT),
        };
        let center = lands(n, true);
        // A single ease through the arc preserves speed at contact.
        let sweep = smooth((time - (center - 0.073)) / 0.146) * 2.;
        let (a, b, t) = if sweep < 1. {
            (wind, strike, sweep)
        } else {
            (strike, follow, sweep - 1.)
        };
        let mut pose = self.pose(a);
        pose.blend(self.pose(b), t);
        pose
    }

    /// Armed actions in Open Mat share the same weapon and shield basis
    /// as room melee. Sample the windup, contact and follow-through from the
    /// supplied action clock, independent of renderer framerate.
    pub(crate) fn mat_frame(
        &self,
        animation: game_sim::mobpit::sparring::Animation,
        age: f64,
        cue: f64,
        duration: f64,
        recoil: f64,
    ) -> Frame {
        use crate::motion_bank::Clip;
        use game_sim::mobpit::sparring::Animation::*;
        let armed = Self {
            sword: true,
            shield: true,
            ..*self
        };
        let ready = Key {
            cover: 0.21,
            turn: [-15., -24., 8., 2.],
            edge: [-0.16, 1., 0.56],
            ..READY
        };
        let mut upper = armed.pose(ready);
        let mut frame = Clip::Guard.sample(age * 0.006);
        match animation {
            SwordSlash | SwordCleave => {
                let (wind, hit, follow) = if animation == SwordSlash {
                    (
                        Key {
                            turn: [-24., -39., 7., 0.],
                            offset: [-0.068, -0.145, -0.051],
                            ..WIDE
                        },
                        Key {
                            turn: [-4., 10., 10., 8.],
                            ..CROSS
                        },
                        Key {
                            turn: [8., 21., 8., 0.],
                            ..HIGH_LEFT
                        },
                    )
                } else {
                    (
                        Key {
                            turn: [-26., -48., -7., 1.],
                            // Load the back leg before the edge starts down.
                            offset: [-0.068, -0.122, -0.155],
                            ..CROWN
                        },
                        Key {
                            // Uncoil through the hips first. Keep the sword
                            // shoulder high enough to drive the edge down.
                            turn: [-10., -10., 5., -14.],
                            offset: [-0.052, -0.071, -0.052],
                            ..CHOP
                        },
                        Key {
                            turn: [12., 20., 18., 0.],
                            offset: [0.057, -0.178, 0.098],
                            ..FINISH
                        },
                    )
                };
                let attack = age <= cue;
                let mut stroke = if attack {
                    let mut windup = armed.pose(wind);
                    windup.blend(armed.pose(hit), smooth((age - cue * 0.37) / (cue * 0.63)));
                    windup
                } else {
                    let mut release = armed.pose(hit);
                    release.blend(armed.pose(follow), smooth((age - cue) / 5.5));
                    release
                };
                let weight = smooth(age / (cue * 0.37))
                    * smooth((duration - age) / (duration - cue - 3.).max(1.));
                // Keep the shield between the body and the other fighter
                // while the weapon arm cuts.
                for index in 10..14 {
                    stroke.q[index] = stroke.q[index].slerp(upper.q[index], 0.6);
                }
                upper.blend(stroke, weight);
                let capture = if attack {
                    Clip::Strike.sample(age / cue)
                } else {
                    Clip::Recover.sample((age - cue) / (duration - cue))
                };
                frame.blend(&capture, 0.3 * weight);
            }
            ShieldCover | ShieldBash => {
                let mut shield = armed.guard(&Melee::default());
                if animation == ShieldBash {
                    let attack = smooth(age / cue) * smooth((duration - age) / (duration - cue));
                    shield.hips.z += 0.11 * attack;
                    shield.q[1] = Q::from_rotation_x(0.15 * attack) * shield.q[1];
                    upper.blend(shield, attack.max(0.45));
                } else {
                    upper = shield;
                    upper.hips.z -= 0.065 * recoil;
                    upper.q[2] *= Q::from_rotation_x(-0.22 * recoil);
                }
            }
            ArmedReaction => {
                let fade =
                    recoil.max((std::f64::consts::PI * (age / duration.max(1.)).min(1.)).sin());
                upper.hips.y -= 0.07 * fade;
                upper.hips.z -= 0.07 * fade;
                upper.q[2] *= Q::from_rotation_x(-0.26 * fade);
            }
            _ => {}
        }
        frame.q[..14].copy_from_slice(&upper.q);
        frame.hips = upper.hips;
        frame
    }

    // Preserve a rigid sword grip by selecting a reachable elbow plane
    // before the final anatomy pass. The two links still reach the same
    // wrist point. Weight the authored elbow position when several planes
    // fit so successive cuts retain a continuous arm path.
    fn fit_grip(&self, parent: Q, reach: V, hand: Q, pole: V, contact: bool) -> [Q; 3] {
        let u = self.upper[0];
        let f = self.fore[0];
        let chain = crate::anatomy::Limb::arm(u, f);
        let axis = reach.normalize_or(V::Z);
        let pole = (pole - axis * pole.dot(axis)).normalize_or(-V::Y);
        let (a, b) = bend(u.length(), f.length(), reach, pole);
        let shoulder = align(u, f, a, b);
        let hinge = Q::from_rotation_arc(f.normalize(), shoulder.inverse() * b);
        let evaluate = |mut q: [Q; 3]| {
            chain.constrain(&mut q);
            let upper = parent * q[0];
            let lower = upper * q[1];
            let wrist = upper * u + lower * f;
            let elbow = upper * u;
            let forward = (elbow - axis * elbow.dot(axis)).normalize_or(pole);
            let error = (lower * q[2]).angle_between(hand);
            let cost = error * error
                + wrist.distance_squared(reach) * 8.
                + (if contact { 0.015 } else { 0.12 }) * (1. - forward.dot(pole));
            (cost, q, error, wrist.distance(reach))
        };
        let swivel_fit = |swivel: f64| {
            let arm = Q::from_axis_angle(axis, swivel) * shoulder;
            evaluate([
                parent.inverse() * arm,
                hinge,
                (arm * hinge).inverse() * hand,
            ])
        };
        // A fixed wall cannot yield like a sparring partner. Allow a more
        // oblique wrist when finding the first feasible contact.
        let mut best = evaluate(chain.grip(parent, a, b, reach, hand, 45.));
        if best.2 < 0.01 && best.3 < 0.004 {
            return best.1;
        }
        let direct = swivel_fit(0.);
        if direct.0 < best.0 {
            best = direct;
        }
        let mut swivel = 0.;
        for step in [-1, 1, -2, 2, -3, 3, -4, 4] {
            let angle = f64::from(step) * 40_f64.to_radians();
            let candidate = swivel_fit(angle);
            if candidate.0 < best.0 {
                best = candidate;
                swivel = angle;
            }
        }
        for step in [20_f64, 7.] {
            let middle = swivel;
            for angle in [middle - step.to_radians(), middle + step.to_radians()] {
                let candidate = swivel_fit(angle);
                if candidate.0 < best.0 {
                    best = candidate;
                    swivel = angle;
                }
            }
        }
        best.1
    }

    fn refit_sword(&self, melee: &Melee, body: &mut Frame) {
        let parent = [0, 1, 2, 3, 6]
            .into_iter()
            .fold(Q::IDENTITY, |q, k| q * body.q[k]);
        let upper = parent * body.q[7];
        let lower = upper * body.q[8];
        let authored = lower * body.q[9];
        let hand = melee.free_grip.get().map_or(authored, |prior| {
            let angle = prior.angle_between(authored);
            let budget = (melee.dt.max(1. / 120.) * 48.).min(0.85);
            prior.slerp(authored, (budget / angle.max(1e-6)).min(1.))
        });
        let elbow = upper * self.upper[0];
        let reach = elbow + lower * self.fore[0];
        let mut limited = [body.q[7], body.q[8], body.q[9]];
        crate::anatomy::Limb::arm(self.upper[0], self.fore[0]).constrain(&mut limited);
        let direction = (parent * limited[0] * limited[1] * limited[2]) * self.blade.normalize();
        if direction.angle_between(hand * self.blade.normalize()) < 0.015
            && hand.angle_between(authored) < 0.015
        {
            melee
                .free_grip
                .set(Some(parent * limited[0] * limited[1] * limited[2]));
            return;
        }
        let q = self.fit_grip(parent, reach, hand, elbow, false);
        body.q[7..10].copy_from_slice(&q);
        melee.free_grip.set(Some(parent * q[0] * q[1] * q[2]));
    }

    // Choose a contact transform the anatomical wrist can actually realize.
    // Retain the intended edge and strong/weak part of the blade first; only
    // swivel the grip or alter the point along the blade if it would miss.
    fn sword_contact(
        &self,
        melee: &Melee,
        wall: Solid,
        stop: &Stop,
        contact: SwordContact,
    ) -> ([Q; 3], V) {
        let SwordContact {
            parent,
            socket,
            upper: arm,
            forearm: fore,
            hand,
            target,
            grip: requested,
            along: requested_along,
            weight,
        } = contact;
        let back = stop.back;
        let since = stop.since;
        let normal = wall.normal;
        let previous = melee.weapon_grip.get();
        let step = (melee.dt.max(1. / 120.) * 28.8).min(0.45);
        let angle_step = (melee.dt.max(1. / 120.) * 44.).min(0.8);
        let lean_step = (melee.dt.max(1. / 120.) * 12.).min(0.18);
        let palm = self.knuckle.normalize();
        let edge = (self.blade - palm * self.blade.dot(palm)).normalize();
        let hilt = palm * 0.071 - palm.cross(edge) * 0.034;
        let elbow = arm * self.upper[0];
        let from = elbow + fore * self.fore[0];
        let span = 0.985 * (self.upper[0].length() + self.fore[0].length());
        let aim = requested * edge;
        let fit = |grip: Q, along: f64| {
            let reach = target - socket - grip * (hilt + edge * along);
            let lean =
                reach.normalize_or(V::Z) * (reach.length() - span).clamp(0., 0.5) * (1. - back);
            let q = self.fit_grip(parent, reach - lean, grip, elbow, true);
            let a = parent * q[0];
            let f = a * q[1];
            let r = f * q[2];
            let wrist = socket + lean + a * self.upper[0] + f * self.fore[0];
            let start = wrist + r * hilt;
            let ray = r * edge;
            let tip = start + ray * 0.913;
            let miss = (start + ray * (target - start).dot(ray).clamp(0., 0.913)).distance(target);
            let intrusion = (-(tip - target).dot(normal))
                .max(-(start - target).dot(normal))
                .max(0.);
            let jump = previous.map_or(0., |p| {
                (socket + from.lerp(wrist - socket, weight)).distance(p.wrist)
            });
            let turn = previous.map_or(0., |p| r.angle_between(p.rotation));
            let error = miss * miss * 100.
                + (intrusion - 0.09).max(0.).powi(2) * 120.
                + ray.angle_between(aim).powi(2) * 0.04
                + r.angle_between(requested).powi(2) * 0.005
                + (along - requested_along).powi(2) * 0.04
                + (jump - step * 0.25).max(0.).powi(2) * 20.
                + (jump - step * 0.92).max(0.).powi(2) * 300.
                + (turn - angle_step).max(0.).powi(2) * 0.8;
            GripFit {
                cost: error,
                joints: q,
                lean,
                wrist,
                rotation: r,
                miss,
                penetration: intrusion,
                along,
            }
        };
        let mut best = if weight < 0.001 {
            GripFit {
                cost: 0.,
                joints: self.fit_grip(parent, from, hand, elbow, true),
                lean: V::ZERO,
                wrist: socket + from,
                rotation: hand,
                miss: 0.,
                penetration: 0.,
                along: requested_along,
            }
        } else {
            fit(requested, requested_along)
        };
        if let Some(previous) = previous.filter(|_| weight >= 0.001) {
            for grip in [previous.rotation, previous.rotation.slerp(requested, 0.15)] {
                let candidate = fit(grip, previous.along);
                if candidate.cost < best.cost {
                    best = candidate;
                }
            }
        }
        let seek = since <= 0.055;
        if seek && (best.miss > 0.01 || best.penetration > 0.10) {
            // First rotate the handle within the grip and change the
            // contact parameter, keeping the cutting edge in its arc.
            'roll: for along in [
                requested_along,
                (requested_along + 0.16).min(0.913),
                (requested_along - 0.16).max(0.18),
                0.9,
            ] {
                for degrees in [-35_f64, 35., -70., 70., -105., 105.] {
                    let orientation = Q::from_axis_angle(aim, degrees.to_radians()) * requested;
                    let candidate = fit(orientation, along);
                    if candidate.cost < best.cost {
                        best = candidate;
                    }
                    if best.miss < 0.008 && best.penetration < 0.09 && best.cost < 0.04 {
                        break 'roll;
                    }
                }
            }
        }
        if seek && (best.miss > 0.025 || best.penetration > 0.12) {
            // The wall limits how much of the blade may project past the
            // contact. Flex the stroke in the tangent plane if necessary.
            let tangent = (aim - normal * aim.dot(normal)).normalize_or(V::Y);
            'plane: for angle in [-30_f64, 0., 30.] {
                let side = Q::from_axis_angle(normal, angle.to_radians()) * tangent;
                for depth in [0., 0.24, 0.48] {
                    let direction = side * (1_f64 - depth * depth).sqrt() - normal * depth;
                    for along in [requested_along, 0.9, (requested_along - 0.2).max(0.18)] {
                        for degrees in [-45_f64, 0., 45., 90., -90.] {
                            let base = Q::from_rotation_arc(aim, direction) * requested;
                            let candidate = fit(
                                Q::from_axis_angle(direction, degrees.to_radians()) * base,
                                along,
                            );
                            if candidate.cost < best.cost {
                                best = candidate;
                            }
                            if best.miss < 0.008 && best.penetration < 0.09 && best.cost < 0.06 {
                                break 'plane;
                            }
                        }
                    }
                }
            }
        }
        let GripFit {
            joints: mut q,
            lean: full_lean,
            wrist,
            rotation,
            along,
            ..
        } = best;
        let desired_lean = full_lean * weight;
        let mut lean = previous.map_or(desired_lean, |p| {
            p.lean + (desired_lean - p.lean).clamp_length_max(lean_step)
        });
        if weight < 0.999 || lean.distance(full_lean) > 0.001 {
            let point = from.lerp(wrist - socket, weight) - lean;
            let grip = hand.slerp(rotation, weight);
            q = self.fit_grip(parent, point, grip, elbow, true);
        }
        // Keep the entire returning blade on this side of a wall even
        // while the contact grip blends out.
        let actual = |q: [Q; 3], lean: V| {
            let a = parent * q[0];
            let f = a * q[1];
            (
                socket + lean + a * self.upper[0] + f * self.fore[0],
                f * q[2],
            )
        };
        if let Some(previous) = previous {
            let (point, rotation) = actual(q, lean);
            let distance = point.distance(previous.wrist);
            let wrist_progress = (step / distance.max(1e-6)).min(1.);
            let angle = previous.rotation.angle_between(rotation);
            let turn_progress = if (0.0..0.055).contains(&since) {
                1.
            } else {
                (angle_step / angle.max(1e-6)).min(1.)
            };
            let t = wrist_progress.min(turn_progress);
            if t < 1. {
                let reach = previous.wrist.lerp(point, wrist_progress) - socket - lean;
                q = self.fit_grip(
                    parent,
                    reach,
                    previous.rotation.slerp(rotation, t),
                    elbow,
                    true,
                );
            }
        }
        for _ in 0..2 {
            let (hand, rotation) = actual(q, lean);
            let start = hand + rotation * hilt;
            let tip = start + rotation * edge * 0.913;
            let penetration = (-(tip - wall.at).dot(normal)).max(-(start - wall.at).dot(normal));
            let allowance = if since > 0.17 { 0.003 } else { 0.12 };
            if penetration <= allowance {
                break;
            }
            let reach = hand - socket - lean + normal * (penetration - allowance);
            q = self.fit_grip(parent, reach, rotation, elbow, true);
        }
        let (wrist, rotation) = actual(q, lean);
        let start = wrist + rotation * hilt;
        let tip = start + rotation * edge * 0.913;
        let penetration = (-(tip - wall.at).dot(normal)).max(-(start - wall.at).dot(normal));
        if since > 0.17 && penetration > 0.01 {
            lean += normal * (penetration - 0.01);
        }
        let (wrist, rotation) = actual(q, lean);
        melee.weapon_grip.set(Some(WeaponGrip {
            rotation,
            along,
            wrist,
            lean,
        }));
        (q, lean)
    }

    pub fn apply(&self, melee: &Melee, motion: &Motion, body: &mut Frame) -> Footwork {
        let fists = if self.sword { 0. } else { melee.fists };
        let ready = melee.stance.max(fists);
        if !self.sword {
            melee.free_grip.set(None);
        }
        let mut feet = Footwork::default();
        if self.sword && ready < 0.999 {
            // Rest the point outside the forward leg. A shortest-arc
            // rotation preserves the grip's roll and the arm's breathing.
            // Let the recorded counter-swing carry the wrist when running.
            let parent = [0, 1, 2, 3, 6, 7, 8]
                .into_iter()
                .fold(Q::IDENTITY, |rotation, i| rotation * body.q[i]);
            let forward = body.q[9] * self.blade.normalize();
            let aim = parent.inverse() * V::new(-0.47, -0.58, 0.72).normalize();
            let tilt = Q::from_rotation_arc(forward, aim);
            body.q[9] = Q::IDENTITY.slerp(tilt, (1. - ready) * (1. - motion.moving)) * body.q[9];
        }
        if ready < 0.001 {
            if self.sword {
                self.refit_sword(melee, body);
            }
            return feet;
        }
        let (attack, _) = motion.slash();
        let ready_pose = if !self.sword {
            BOXER
        } else if self.shield {
            Key {
                cover: 0.64,
                turn: [-15., -24., 8., 2.],
                edge: [-0.16, 1., 0.56],
                ..READY
            }
        } else {
            READY
        };
        let ready_pose = match melee.solid {
            // No room to point it forward.
            Some(_) if self.sword => Key {
                arm: [-0.55, -1., 0.02],
                fore: [0.2, 0.75, 0.72],
                edge: [-0.3, 1., 0.05],
                ..ready_pose
            },
            _ => ready_pose,
        };
        let mut pose = self.pose(ready_pose);
        let mut weight =
            (ready * (1. - 0.69 * motion.moving)).max(fists * (1. - 0.30 * motion.moving));
        if melee.guard > 0.001 {
            pose.blend(self.guard(melee), melee.guard);
            weight = weight.max(melee.guard);
        }
        if self.sword && melee.cut > 0 && melee.since_cut < 0.65 {
            // Leave the blade on the finishing side for the next windup.
            // A broken chain settles back to the equipment stance.
            let time = melee.since_cut;
            let at = lands(melee.cut(), true);
            let stop = melee.solid.map(|s| s.stop(time, at));
            let mut cut = self.cut(melee.cut(), stop.as_ref().map_or(time, |s| s.time));
            if time < 0.075 && matches!((melee.lead, melee.cut), (1, 2) | (2, 3)) {
                cut.blend(
                    self.pose(if melee.lead == 1 { HIGH_LEFT } else { WIDE }),
                    1. - smooth(time / 0.075),
                );
            }
            let end = if melee.cut() == 3 { 0.31 } else { 0.43 };
            let lift = if matches!((melee.lead, melee.cut), (1, 2) | (2, 3)) {
                1.
            } else {
                smooth(time / 0.071)
            };
            let kept = match stop {
                Some(stop) => 1. - stop.back,
                None => smooth((0.65 - time) / (0.65 - end)),
            };
            pose.blend(cut, lift * kept * (1. - melee.guard));
            weight = weight.max(attack);
        }
        if let Some((direction, t)) = melee.dash.filter(|(_, t)| *t < 0.38) {
            let ease = smooth(t / 0.058) * smooth((0.38 - t) / 0.18);
            let (side, forward) = direction.sin_cos();
            let load = 1. - smooth((t - 0.05) / 0.08) + smooth((t - 0.16) / 0.072);
            let evade = Key {
                turn: [-9., -18., 13. + 14. * forward, -23. * side],
                offset: [0.08 * side, -0.085 - 0.09 * load, 0.074 * forward],
                arm: [-0.75 - 0.44 * side, -0.78, -0.26 * forward],
                fore: [-0.08, -0.06, 1.],
                edge: [-0.66, 0.04, 1.],
                fist: [0., -1., 0.2],
                cover: 0.15,
            };
            pose.blend(self.pose(evade), ease * (1. - attack));
            weight = weight.max(ease);
            feet.dodge = ease;
            feet.slide = V::new(side, 0., forward);
            feet.air = (std::f64::consts::PI * smooth((t - 0.035) / 0.18)).sin();
        }
        feet.stance = weight * (1. - motion.moving);
        // Breathing and grip stay in the base layer. Retain a little of
        // the recorded first cut, especially in the shoulder girdle.
        for (i, (joint, target)) in body.q.iter_mut().zip(pose.q).enumerate() {
            let capture = if melee.cut() == 1 && i < 9 {
                0.12 * attack
            } else {
                0.
            };
            *joint = joint.slerp(target, weight * (1. - capture));
        }
        let mut hips = pose.hips;
        hips.z *= 1. - 0.76 * motion.moving;
        body.hips = body.hips.lerp(
            hips,
            weight * (1. - 0.42 * motion.moving * (1. - feet.dodge)),
        );
        if self.sword {
            self.refit_sword(melee, body);
        }
        feet
    }

    /// Put the edge or the knuckles on the solid thing that a strike meets, and
    /// throw them back from it. `hips` is where the body hangs. Returns where
    /// it has to lean, if an arm is too short.
    pub fn meet(&self, melee: &Melee, body: &mut Frame, hips: V) -> V {
        let Some(solid) = melee.solid.filter(|_| melee.cut > 0) else {
            melee.weapon_grip.set(None);
            return V::ZERO;
        };
        let cut = melee.cut();
        let stop = solid.stop(melee.since_cut, lands(cut, self.sword));
        let touch = if self.sword {
            smooth(stop.since / 0.10 + 1.)
        } else {
            stop.touch
        };
        let weight = touch * (1. - stop.free) * (1. - melee.guard);
        if weight < 0.001 && (!self.sword || stop.since < 0.) {
            return V::ZERO;
        }
        if self.sword && weight >= 0.001 {
            // The final anatomy pass limits elevated clavicles to 0.12 rad.
            // Carry this restriction into the contact solve, transferring
            // the old orientation to the humerus before finding its socket.
            let collar = body.q[6];
            let angle = collar.angle_between(Q::IDENTITY);
            if angle > 0.12 {
                let fitted = Q::IDENTITY.slerp(collar, 0.12 / angle);
                body.q[7] = fitted.inverse() * collar * body.q[7];
                body.q[6] = fitted;
            }
        }
        // The jab is the left hand's.
        let i = usize::from(!self.sword && cut == 1);
        let base = 6 + 4 * i;
        // The blow goes through the chest too.
        let jolt = smooth(stop.since / 0.03) * smooth((0.2 - stop.since) / 0.15);
        body.q[2] = Q::from_rotation_x(-0.11 * jolt) * body.q[2];

        let mut turn = Q::IDENTITY;
        let mut socket = hips;
        for (q, offset) in [0, 1, 2, 3, base].into_iter().zip(self.chain[i]) {
            turn *= body.q[q];
            socket += turn * offset;
        }
        let parent = turn;
        let arm = parent * body.q[base + 1];
        let fore = arm * body.q[base + 2];
        let hand = fore * body.q[base + 3];
        if self.sword && weight < 0.001 {
            let palm = self.knuckle.normalize();
            let edge = (self.blade - palm * self.blade.dot(palm)).normalize();
            let wrist = socket + arm * self.upper[0] + fore * self.fore[0];
            let hilt = wrist + hand * (palm * 0.071 - palm.cross(edge) * 0.034);
            let tip = hilt + hand * edge * 0.913;
            let penetration =
                (-(tip - solid.at).dot(solid.normal)).max(-(hilt - solid.at).dot(solid.normal));
            if penetration < 0.004
                && melee
                    .weapon_grip
                    .get()
                    .is_none_or(|p| p.lean.length_squared() < 0.000001)
            {
                melee.weapon_grip.set(None);
                return V::ZERO;
            }
        }
        let (long, short) = (self.upper[i].length(), self.fore[i].length());
        let reach = 0.985 * (long + short);

        let bounce = if solid.wood { 0.07 } else { 0.24 };
        let target = solid.at + solid.normal * (bounce * stop.back);
        let mut knuckle = self.knuckle.normalize();
        if i == 1 {
            knuckle.x = -knuckle.x;
        }
        let along = 0.45 + 0.39 * ((solid.at.z - 0.5) / 0.45).clamp(0., 1.);
        let (grip, wrist) = if self.sword {
            let edge = (self.blade - knuckle * self.blade.dot(knuckle)).normalize();
            // Where the hand is when the edge lands: over a cut from below,
            // beside one from the side and under one from above.
            // It is thrown back to where it came from.
            let (side, from, fist) = match cut {
                _ if solid.at.y < 0.6 => ([0.1, -1.], [-1., -0.3], RISE.fist),
                2 => ([0.95, 0.3], [0.6, 1.], CROSS.fist),
                3 => ([0.12, 1.], [-0.1, 1.], CHOP.fist),
                _ => ([0.3, -1.], [-1., -0.3], RISE.fist),
            };
            let flat = |[x, y]: [f64; 2]| V::new(x, y, 0.).normalize();
            let side = flat(side).lerp(flat(from), stop.back).normalize();
            let fist = V::from(fist).lerp(V::from(READY.fist), stop.back);
            // With the tip from afar, and with the strong half close up. There
            // it lies flatter, so that the tip stays out.
            let ahead = ((target.z - 0.32) / along).min(0.1 / (0.913 - along));
            // A blade that hits stone rings.
            let ring = if solid.wood { 0. } else { 0.055 };
            let ring = ring * (stop.since.max(0.) * 190.).sin() * (-stop.since / 0.035).exp();
            let ahead = ahead.clamp(-0.1, 0.96) * (1. - 0.45 * stop.back) + ring;
            let ahead = ahead.min(0.99);
            let aim = side * (1. - ahead * ahead).sqrt() + V::Z * ahead;
            let grip = align(edge, knuckle, aim, fist);
            let on = knuckle * 0.071 - knuckle.cross(edge) * 0.034 + edge * along;
            (grip, target - grip * on)
        } else {
            let aim = (target - socket).normalize();
            let grip = Q::from_rotation_arc(hand * knuckle, aim) * hand;
            (grip, target - aim * (self.knuckle.length() + 0.015))
        };

        let away = wrist - socket;
        let short_of = (away.length() - reach).clamp(0., 0.5);
        let lean = away.normalize_or(V::Z) * (short_of * weight * (1. - stop.back));
        if self.sword {
            let (fitted, lean) = self.sword_contact(
                melee,
                solid,
                &stop,
                SwordContact {
                    parent,
                    socket,
                    upper: arm,
                    forearm: fore,
                    hand,
                    target,
                    grip,
                    along,
                    weight,
                },
            );
            body.q[7..10].copy_from_slice(&fitted);
            melee
                .free_grip
                .set(Some(parent * fitted[0] * fitted[1] * fitted[2]));
            return lean;
        }
        // The elbow stays down and out.
        let out = if i == 0 { -0.7 } else { 0.7 };
        let (a, b) = bend(long, short, wrist - socket - lean, V::new(out, -1., -0.25));
        let arm = Q::from_rotation_arc(arm * self.upper[i].normalize(), a) * arm;
        let fore = Q::from_rotation_arc(fore * self.fore[i].normalize(), b) * fore;
        for (joint, q) in [
            (base + 1, parent.inverse() * arm),
            (base + 2, arm.inverse() * fore),
            (base + 3, fore.inverse() * grip),
        ] {
            body.q[joint] = body.q[joint].slerp(q, weight);
        }
        lean
    }
}

#[derive(Default)]
pub struct Footwork {
    stance: f64,
    dodge: f64,
    slide: V,
    air: f64,
}

impl Footwork {
    pub fn weight(&self) -> f64 {
        self.stance.max(self.dodge)
    }

    pub fn target(
        &self,
        side: f64,
        rest: V,
        height: f64,
        ankle: V,
        pitch: f64,
        weight: f64,
    ) -> (V, f64, f64) {
        let mut planted = V::new(
            side * 0.205 * rest.y,
            height,
            rest.z + 0.176 * rest.y * side,
        );
        if self.dodge > 0. {
            let lead = if self.slide.x.abs() > 0.35 {
                self.slide.x
            } else {
                self.slide.z
            };
            let reach = if lead * side > 0. { 1. } else { -1. };
            planted.z *= 1. - self.dodge;
            planted.x *= 1. - 0.28 * self.dodge;
            planted += self.slide * (reach * 0.245 * self.dodge);
            planted.y += (0.11 - 0.045 * reach) * self.air * self.dodge;
        }
        let t = self.weight();
        (
            ankle.lerp(planted, t),
            pitch * (1. - t),
            weight + (1. - weight) * t,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion_bank::Clip;
    use std::f64::consts::PI;

    use crate::rig_fixture::{hand, player};

    fn gear(name: &str) -> Rig {
        player(name).0
    }

    fn sword(rig: &Rig, q: &[Q]) -> V {
        let wrist = [0, 1, 2, 3, 6, 7, 8, 9]
            .into_iter()
            .fold(Q::IDENTITY, |a, i| a * q[i]);
        wrist * rig.blade.normalize()
    }

    #[test]
    fn resting_blade_clears_the_knee_without_changing_a_bare_hand() {
        for name in ["kael", "lyra"] {
            let mut rig = gear(name);
            let idle = Clip::Idle.sample(0.);
            let mut posed = idle;
            rig.apply(&Melee::default(), &Motion::default(), &mut posed);
            let point = sword(&rig, &posed.q);
            assert!(point.x < -0.4 && point.y < -0.5 && point.z > 0.6);
            rig.sword = false;
            let mut bare = idle;
            rig.apply(&Melee::default(), &Motion::default(), &mut bare);
            assert_eq!(idle.q, bare.q);
        }
    }

    #[test]
    fn equipment_faces_the_blow_and_the_cuts_cross_in_order() {
        for name in ["kael", "lyra"] {
            let mut rig = gear(name);
            assert!(rig.shield);
            let guard = rig.guard(&Melee::default());
            {
                let elbow = [0, 1, 2, 3, 10, 11, 12]
                    .into_iter()
                    .fold(Q::IDENTITY, |a, i| a * guard.q[i]);
                let normal = elbow * rig.fore[1].cross(rig.upper[1]).normalize();
                assert!(normal.z > 0.95);
            }
            rig.shield = false;
            {
                let guard = rig.guard(&Melee::default());
                let edge = sword(&rig, &guard.q);
                assert!(edge.x > 0.7 && edge.y > 0.45);
            }
            let edge = |stage, t| sword(&rig, &rig.cut(stage, t).q);
            assert!(edge(1, 0.04).y < 0. && edge(1, 0.20).y > 0.75);
            assert!(edge(2, 0.04).x > 0.5 && edge(2, 0.21).x < -0.8);
            assert!(edge(3, 0.07).y > 0.7 && edge(3, 0.23).y < -0.4);
            for (stage, t) in [(1, 0.118), (2, 0.126), (3, 0.15)] {
                assert!(edge(stage, t).z > 0.8);
            }
        }
    }

    #[test]
    fn an_unarmed_chain_samples_three_different_contact_poses() {
        for (cut, time) in [(1, 0.43), (2, 0.8), (3, 1.80)] {
            let move_ = Melee {
                cut,
                ..Default::default()
            };
            assert_eq!(move_.punch_time(0.125), time);
            assert!(move_.punch_time(0.) < time && move_.punch_time(0.36) > time);
        }
    }

    #[test]
    fn chained_cuts_preserve_weapon_continuity_at_the_cooldown_boundary() {
        for name in ["lyra", "kael"] {
            let rig = gear(name);
            let mut m = Melee::default();
            let mut motion = Motion::default();
            let mut previous = V::ZERO;
            for frame in 0..=210 {
                let stage = frame / 52 + 1;
                let strike = frame % 52 == 0 && stage <= 3;
                m.advance(
                    Action {
                        on_foot: true,
                        combo: stage as u8,
                        strike,
                        ..Default::default()
                    },
                    1. / 120.,
                );
                motion.attack_time = (m.since_cut < 0.4).then_some(m.since_cut);
                let mut pose = Clip::Guard.sample(0.);
                rig.apply(&m, &motion, &mut pose);
                assert!(pose.q.iter().all(|q| q.is_normalized()) && pose.hips.is_finite());
                let tip = sword(&rig, &pose.q);
                if strike && frame > 0 {
                    assert!(tip.dot(previous) > 0.98);
                }
                previous = tip;
            }
            assert_eq!(m.cut(), 3);
        }
    }

    /// Where the hips of both hang.
    const HIPS: V = V::new(0., 0.9652, 0.);

    #[test]
    fn both_rigs_reach_the_generated_grips() {
        use crate::firearms::carry::Carry;
        for name in ["kael", "lyra"] {
            let rig = gear(name);
            for slot in [2, 3, 4, 5, 8] {
                for stance in 0..=3 {
                    let arms = slot | (128 << 18) | (3 << 15) | (stance << 13) | (1 << 12);
                    let mut carry = Carry::read(arms, 9 << 28).unwrap();
                    carry.follow(carry, 0.01);
                    assert_eq!(carry.kit.seed, 9);
                    let mut hips = V::Y * 0.9652;
                    let mut frame = Clip::Idle.sample(0.);
                    carry.pose(&rig, &mut frame, &mut hips, V::ONE);
                    for (i, goal) in carry.wrists().into_iter().enumerate() {
                        let (at, q) = hand(&rig, i, &frame, hips);
                        assert!(q.is_normalized());
                        let error = (at - goal).length();
                        assert!(
                            error < 0.046,
                            "{name} slot {slot} stance {stance} hand {i} missed by {error}"
                        );
                    }
                }
            }
        }
    }

    /// Where the blade begins in a hand, and where it ends.
    fn blade(rig: &Rig, (at, turn): (V, Q)) -> [V; 2] {
        let grip = rig.knuckle.normalize();
        let edge = (rig.blade - grip * rig.blade.dot(grip)).normalize();
        let from = grip * 0.071 - grip.cross(edge) * 0.034;
        [from, from + edge * 0.913].map(|on| at + turn * on)
    }

    fn off_the_edge([from, tip]: [V; 2], point: V) -> f64 {
        let along = (point - from).dot(tip - from) / from.distance_squared(tip);
        from.lerp(tip, along.clamp(0.2, 1.)).distance(point)
    }

    #[test]
    fn every_blow_stops_where_it_lands_and_goes_back_from_there() {
        for (name, sword) in [
            ("kael", true),
            ("lyra", true),
            ("kael", false),
            ("lyra", false),
        ] {
            let mut rig = gear(name);
            (rig.sword, rig.shield) = (sword, false);
            let marks = if sword {
                [(1, 0.75), (2, 1.1), (3, 1.45), (1, 0.42), (2, 0.42)]
            } else {
                [(1, 1.4), (2, 1.4), (3, 1.1), (2, 0.75), (1, 0.6)]
            };
            for (cut, height) in marks {
                for far in if sword {
                    [0.5, 0.9, 1.35]
                } else {
                    [0.5, 0.7, 0.9]
                } {
                    let wall = V::new(0.06, height, far);
                    let mut m = Melee::default();
                    let mut motion = Motion::default();
                    let mut deepest = [f64::MIN; 2];
                    let mut before: Option<V> = None;
                    for frame in 0..=52 {
                        m.advance(
                            Action {
                                combo: cut,
                                strike: frame == 0,
                                on_foot: true,
                                ..Default::default()
                            },
                            if frame == 0 { 0. } else { 1. / 120. },
                        );
                        m.solid = Some(Solid {
                            at: wall,
                            normal: V::NEG_Z,
                            wood: false,
                        });
                        let time = f64::from(frame) / 120.;
                        motion.attack_time = (time < 0.4).then_some(time);
                        let mut body = Clip::Guard.sample(0.);
                        rig.apply(&m, &motion, &mut body);
                        let mut hips = HIPS + body.hips;
                        hips += rig.meet(&m, &mut body, hips);
                        assert!(body.q.iter().all(|q| q.is_normalized()));
                        let side = usize::from(!sword && cut == 1);
                        let (at, turn) = hand(&rig, side, &body, hips);
                        let since = time - lands(cut, sword);
                        let what = format!("{name} {sword} {cut} at {far}, {height}: {since:.3}");
                        // Nothing jumps from one frame to the next.
                        if let Some(before) = before.replace(at) {
                            assert!(at.distance(before) < 0.3, "{what}: {}", at.distance(before));
                        }
                        if (0.0..0.05).contains(&since) {
                            let off = if sword {
                                off_the_edge(blade(&rig, (at, turn)), wall)
                            } else {
                                (at.distance(wall) - rig.knuckle.length() - 0.015).abs()
                            };
                            assert!(off < 0.03, "{what}: {off}");
                        }
                        let tip = if sword {
                            at.z.max(blade(&rig, (at, turn))[1].z)
                        } else {
                            at.z + rig.knuckle.length()
                        };
                        if since >= 0. {
                            let late = usize::from(since > 0.17);
                            deepest[late] = deepest[late].max(tip - far);
                        }
                    }
                    // A swing that nothing stops goes a metre further.
                    let what = format!("{name} {sword} {cut} at {far}, {height}: {deepest:?}");
                    assert!(deepest[0] < 0.15 && deepest[1] < 0.02, "{what}");
                }
            }
        }
    }

    #[test]
    fn a_guard_settles_while_it_is_held_and_again_once_the_arms_are_down() {
        let mut m = Melee::default();
        assert!(m.settled());
        let guard = |defense| Action {
            on_foot: true,
            defense,
            ..Default::default()
        };
        m.advance(guard(4), 0.02);
        assert!(m.settled());
        for _ in 0..100 {
            m.advance(guard(0), 0.02);
            assert!(!m.settled());
        }
        for _ in 0..10 {
            m.advance(guard(0), 0.02);
        }
        assert!(m.settled() && m.stance < 0.01);
    }

    #[test]
    fn dodge_stays_facing_through_braking_and_releases_on_time() {
        for direction in [PI / 2., -PI / 2., PI, 0.] {
            let rig = gear("kael");
            let mut state = Melee::default();
            for f in 0..40 {
                state.advance(
                    Action {
                        dashing: f < 10,
                        on_foot: true,
                        direction,
                        ..Default::default()
                    },
                    1. / 60.,
                );
                let mut body = Clip::Idle.sample(0.);
                let feet = rig.apply(&state, &Motion::default(), &mut body);
                if f == 6 {
                    let (a, _, weight) = feet.target(1., V::Y, 0.07, V::ZERO, 0., 0.);
                    assert!(weight > 0.99 && a.y > 0.095);
                    assert!(body.hips.dot(V::new(direction.sin(), 0., direction.cos())) > 0.06);
                }
                if f < 30 {
                    assert!(state.evading());
                }
            }
            assert!(!state.evading());
        }
    }

    #[test]
    fn sustained_feedback_creates_one_contact_and_leaving_foot_mode_resets_it() {
        let mut m = Melee::default();
        for step in 0..30 {
            m.advance(
                Action {
                    on_foot: true,
                    defense: 4,
                    ..Default::default()
                },
                1. / 60.,
            );
            if step == 0 {
                assert_eq!(m.contact(), Some((4, 0.)));
            }
        }
        assert!(m.guarding() && m.brace() > 0.99 && m.contact().is_none());
        m.advance(Action::default(), 1. / 60.);
        assert!(!m.guarding() && m.brace() == 0.);
    }
}
