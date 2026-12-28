//! Authoritative state sampled into a continuous local animation pose. The
//! gait clock measures ground distance across room cuts, not frame count.
use game_sim::mobpit::{drainage::BASIN, ROOM_SIZE};

pub(crate) type Uniforms = [[f32; 4]; 6];

/// Shared mechanical stroke in the skiff's local frame (+X bow, +Y up).
/// Its phase and effort also drive the rider's two-bone arm pose in gait.wgsl.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rowing {
    pub phase: f32,
    pub effort: f32,
}

impl Rowing {
    /// Furthest tip from the swivel, in metres. Even the fully extended
    /// blades fit the same swept radius as the rudder and stem.
    pub const TIP: f32 = 0.805;

    pub fn advance(&mut self, dt: f32, speed: f32, reduced: bool) {
        let target = if reduced || !speed.is_finite() {
            0.
        } else {
            ((speed - 0.18) / 2.8).clamp(0., 1.)
        };
        self.effort += (target - self.effort) * (1. - (-dt * 7.5).exp());
        if !reduced {
            let tempo = (2.65 + 2.0 * self.effort) * (self.effort / 0.22).clamp(0., 1.);
            self.phase = (self.phase + dt * tempo).rem_euclid(std::f32::consts::TAU);
        }
    }

    pub fn lock(side: f32) -> [f32; 3] {
        [0.32, 0.42, 0.56 * side]
    }

    /// Unit direction from the fixed oarlock towards the immersed blade.
    pub fn direction(self, side: f32) -> [f32; 3] {
        let (sin, cos) = self.phase.sin_cos();
        let x = 0.5 * self.effort * cos;
        let y = -0.22 - 0.15 * self.effort - 0.34 * self.effort * sin;
        [x, y, side * (1. - x * x - y * y).max(0.).sqrt()]
    }

    pub fn grip(self, side: f32) -> [f32; 3] {
        let lock = Self::lock(side);
        let dir = self.direction(side);
        std::array::from_fn(|i| lock[i] - 0.39 * dir[i])
    }
}

/// When a blade that met something solid is back, in lengths of a swing.
const BACK: f32 = 1.7;

/// How far a swing is that stops half-way, rests there and goes back.
fn thrown_back(swing: f32) -> f32 {
    const STOP: f32 = 0.53;
    const REST: f32 = 0.3;
    let back = (swing - STOP - REST).max(0.) / (BACK - STOP - REST);
    swing.min(STOP * (1. - 0.9 * back * (2. - back)))
}

/// The side of the foot that went furthest ahead last, by gait_leg_angles of gait.wgsl.
fn leading(stride: f32) -> f32 {
    stride.cos().signum()
}

pub(crate) struct Motion {
    last: Option<[f64; 2]>,
    pub distance: f32,
    /// The side (-1 or 1) of a foot that just came down in front.
    pub landed: Option<f32>,
    stride: f32,
    movement: f32,
    phase: f32,
    clock: f32,
    dead: f32,
    jump: f32,
    previous_swing: u8,
    swing: f32,
    /// Something solid is in the way of this swing.
    pub met: bool,
    charge: f32,
    pub hp: f32,
    flash: f32,
    modes: [f32; 4],
    stroke: f32,
    rowing: Rowing,
}

pub(crate) struct Sample {
    pub room: [i32; 2],
    pub local: [f32; 2],
    pub feet: f32,
    pub height: f32,
    pub tier: u8,
    pub mob: bool,
    pub swing: u8,
    pub charge: f32,
    pub airborne: bool,
    pub dead: bool,
    pub held: bool,
    pub hp: f32,
    pub travel: u8,
    pub water: f32,
    pub rowing_speed: f32,
    pub reduced_motion: bool,
}

impl Motion {
    pub fn new(id: &str, hp: f32) -> Self {
        let seed = id.bytes().fold(0x2a9da67_u32, |n, v| {
            n.wrapping_mul(31).wrapping_add(u32::from(v))
        });
        let phase =
            game_sim::grid::unit(distributed_game_world::variation(seed)) * std::f32::consts::TAU;
        Self {
            last: None,
            distance: 0.,
            landed: None,
            stride: 0.,
            movement: 0.,
            phase,
            clock: 0.,
            dead: 0.,
            jump: 0.,
            swing: -1.,
            previous_swing: 0,
            met: false,
            charge: 0.,
            hp,
            flash: 0.,
            modes: [0.; 4],
            stroke: phase,
            rowing: Rowing { phase, effort: 0. },
        }
    }

    pub fn sample(&mut self, s: Sample, dt_ms: f64) -> Uniforms {
        let dt = (dt_ms.clamp(0., 100.) * 0.001) as f32;
        let now = std::array::from_fn(|i| {
            f64::from(s.room[i]) * f64::from(ROOM_SIZE) + f64::from(s.local[i])
        });
        let first = self.last.is_none();
        let mode = s.travel & 7;
        let mode = if s.mob && !matches!(mode, 1 | 4) {
            0
        } else {
            mode
        };
        let targets = std::array::from_fn(|i| f32::from(mode == i as u8 + 1));
        if first {
            self.modes = targets;
        }
        let travel = self
            .last
            .replace(now)
            .map_or(0., |[x, y]| (now[0] - x).hypot(now[1] - y) as f32);
        self.distance = if !s.held && travel < 0.75 { travel } else { 0. };
        if s.hp < self.hp {
            self.flash = (0.46 + (self.hp - s.hp) / 45.).min(1.);
        } else {
            self.flash *= (-dt * 23.).exp();
        }
        self.hp = s.hp;
        self.landed = None;
        if !s.held {
            self.clock += dt;
            // Reject corrections and respawns. Avoid pumping the torso with
            // the 30 Hz network staircase between interpolated frames.
            let travel = if !s.airborne || mode != 0 {
                self.distance.min(dt * 10.)
            } else {
                0.
            };
            let pace = (travel / (dt * 3.).max(0.001)).min(1.);
            self.movement += (pace - self.movement) * (1. - (-dt * 13.).exp());
            let before = leading(self.stride);
            self.stride =
                (self.stride + travel * (4.8 / s.height).clamp(2., 4.1)) % std::f32::consts::TAU;
            let now = leading(self.stride);
            self.landed = (now != before && self.movement > 0.5).then_some(now);
            let blend = 1. - (-dt * 9.5).exp();
            for (weight, target) in self.modes.iter_mut().zip(targets) {
                *weight += (target - *weight) * blend;
            }
            // Swim and dive stroke rhythm remains continuous while treading
            // water and across room cuts. Skating/rowing settle when idle.
            let active = self.movement;
            let tempo = if s.mob {
                // Both scarabs and guardians tread even while stationary.
                let paddle = if s.tier <= 1 {
                    2.35 + 4.3 * active
                } else {
                    1.65 + 3.1 * active
                };
                paddle * self.modes[0] + (0.45 + 3.8 * active) * self.modes[3]
            } else {
                (0.75 + 2.7 * active) * self.modes[0]
                    + (1.05 + 4.3 * active) * self.modes[1]
                    + (0.55 + 2.6 * active) * self.modes[2]
                    + (0.32 + 3.15 * active) * self.modes[3]
            };
            if !s.mob || !s.reduced_motion {
                self.stroke = (self.stroke + dt * tempo).rem_euclid(std::f32::consts::TAU);
            }
            self.rowing.advance(
                dt,
                if mode == 3 { s.rowing_speed } else { 0. },
                s.reduced_motion,
            );
            self.dead = if s.dead {
                (self.dead + dt * 3.35).min(1.)
            } else {
                0.
            };
            self.jump += (f32::from(s.airborne) - self.jump) * (1. - (-dt * 18.).exp());
            if s.swing > self.previous_swing || (s.mob && self.charge > 0.68 && s.charge == 0.) {
                self.swing = 0.;
                self.met = false;
            } else if self.swing >= 0. {
                self.swing += dt / if s.mob { 0.29 } else { 0.225 };
                if self.swing >= if self.met { BACK } else { 1. } {
                    self.swing = -1.;
                }
            }
            self.charge += (s.charge - self.charge) * (1. - (-dt * 29.).exp());
            self.previous_swing = s.swing;
        }
        let water = if s.water.is_finite() {
            s.water
        } else {
            BASIN.level()
        };
        [
            [self.clock, self.stride, self.movement, s.height],
            [
                f32::from(s.mob),
                f32::from(s.tier),
                if self.met {
                    thrown_back(self.swing)
                } else {
                    self.swing
                },
                self.charge,
            ],
            [
                self.jump,
                self.dead,
                self.phase,
                (water - s.feet).clamp(0., 4.),
            ],
            [self.flash, s.feet, water, 0.],
            self.modes,
            [self.stroke, 0., self.rowing.phase, self.rowing.effort],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn step(x: f32) -> Sample {
        Sample {
            room: [-1, -2],
            local: [x, 0.],
            feet: -1.,
            height: 1.8,
            tier: 0,
            mob: false,
            swing: 0,
            charge: 0.,
            airborne: false,
            dead: false,
            held: false,
            hp: 100.,
            travel: 0,
            water: BASIN.level(),
            rowing_speed: 0.,
            reduced_motion: false,
        }
    }

    #[test]
    fn feet_keep_their_stride_and_depth_through_a_flooded_cut() {
        let mut actor = Motion::new("local", 100.);
        actor.sample(step(19.95), 33.);
        let mut next = step(-19.95);
        next.room[0] = 0;
        let v = actor.sample(next, 33.);
        assert!((actor.distance - 0.1).abs() < 1e-5);
        assert!((v[0][1] - 0.1 * 4.8 / 1.8).abs() < 1e-5);
        assert!((v[2][3] - 0.52).abs() < 1e-5);
        assert_eq!(actor.sample(step(0.), 33.)[0][1], v[0][1]);
        assert_eq!(actor.distance, 0.);
    }

    #[test]
    fn a_walker_puts_down_one_foot_after_the_other() {
        let mut actor = Motion::new("giant", 100.);
        let mut landed = Vec::new();
        for i in 0..240 {
            actor.sample(step(-19. + 0.05 * i as f32), 16.);
            landed.extend(actor.landed);
        }
        assert!(landed.len() > 6);
        assert!(landed.windows(2).all(|two| two[0] == -two[1]));
        actor.sample(step(-7.), 16.);
        actor.sample(step(-7.), 16.);
        assert_eq!(actor.landed, None);
    }

    #[test]
    fn travel_modes_blend_continuously_and_follow_the_local_water_level() {
        let mut actor = Motion::new("swimmer", 100.);
        let start = actor.sample(
            Sample {
                travel: 1,
                water: 0.25,
                feet: -0.78,
                ..step(0.)
            },
            16.,
        );
        assert_eq!(start[4], [1., 0., 0., 0.]);
        assert!((start[2][3] - 1.03).abs() < 1e-6);
        let dive = actor.sample(
            Sample {
                travel: 2,
                airborne: true,
                water: 0.25,
                ..step(0.1)
            },
            16.,
        );
        assert!(dive[4][0] > 0. && dive[4][1] > 0. && dive[5][0] > start[5][0]);
        let mut last = dive;
        for _ in 0..60 {
            last = actor.sample(
                Sample {
                    travel: 3,
                    ..step(0.2)
                },
                16.,
            );
        }
        assert!(last[4][2] > 0.99 && last[4][0] < 0.01 && last[4][1] < 0.01);
    }
    #[test]
    fn both_oar_grips_remain_on_the_locks_and_inside_the_seated_arm_reach() {
        let norm = |v: [f32; 3]| (v.iter().map(|x| x * x).sum::<f32>()).sqrt();
        let difference = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| a[i] - b[i]);
        for effort in [0., 0.25, 0.50, 0.75, 1.] {
            for step in 0..360 {
                let phase = step as f32 * std::f32::consts::TAU / 360.;
                let rowing = Rowing { phase, effort };
                for side in [-1., 1.] {
                    let lock = Rowing::lock(side);
                    let grip = rowing.grip(side);
                    assert!((norm(rowing.direction(side)) - 1.).abs() < 1e-6);
                    // Bound every blade vertex for any feather angle, pitch
                    // and roll, including the widest section of the spoon.
                    let direction = rowing.direction(side);
                    let projection = (0..3).map(|i| direction[i] * lock[i]).sum::<f32>();
                    let offset = (norm(lock).powi(2) - projection.powi(2)).max(0.).sqrt();
                    let reach = (projection + Rowing::TIP).hypot(offset + 0.084);
                    assert!(reach <= game_sim::mobpit::living::SKIFF_CLEARANCE_RADIUS);
                    assert!((norm(difference(grip, lock)) - 0.39).abs() < 1e-6);
                    // Actual mesh joints and the seated torso transformation.
                    let pitch = -0.09 - 0.045 * phase.sin() * effort;
                    let shoulder = [
                        0.12 - 0.54 * pitch.sin(),
                        0.23 + 0.54 * pitch.cos(),
                        0.287 * side,
                    ];
                    let arm = [0., 1.30, 0.287 * side];
                    let elbow = [0.075, 1.075, 0.35 * side];
                    let fist = [if side > 0. { 0.24 } else { 0.161 }, 0.893, 0.332 * side];
                    let reach = norm(difference(shoulder, grip));
                    let upper = norm(difference(arm, elbow));
                    let lower = norm(difference(elbow, fist));
                    assert!(reach > (upper - lower).abs() + 0.001);
                    assert!(reach < upper + lower - 0.001);
                }
            }
        }
    }

    #[test]
    fn rowing_phase_uses_relative_speed_and_reduced_motion_settles_the_oars() {
        let mut actor = Motion::new("rower", 100.);
        let mut input = Sample {
            travel: 3,
            ..step(0.)
        };
        let idle = actor.sample(input, 16.);
        input = Sample {
            travel: 3,
            rowing_speed: 4.,
            ..step(0.)
        };
        for _ in 0..60 {
            actor.sample(
                Sample {
                    travel: input.travel,
                    rowing_speed: input.rowing_speed,
                    ..step(0.)
                },
                16.,
            );
        }
        let pulling = actor.sample(
            Sample {
                travel: 3,
                rowing_speed: 4.,
                ..step(0.)
            },
            16.,
        );
        assert!(pulling[5][3] > 0.99);
        assert_ne!(pulling[5][2], idle[5][2]);
        let mut stopped = pulling;
        for _ in 0..60 {
            stopped = actor.sample(
                Sample {
                    travel: 3,
                    rowing_speed: 4.,
                    reduced_motion: true,
                    ..step(0.)
                },
                16.,
            );
        }
        assert_eq!(stopped[5][2], pulling[5][2]);
        assert!(stopped[5][3] < 0.001);
    }

    #[test]
    fn mobs_tread_in_place_and_blend_between_swimming_ice_and_land() {
        for (tier, height) in [(1, 0.9), (2, 1.5), (3, 2.), (4, 2.8)] {
            let mut actor = Motion::new("guardian", 100.);
            let swim = || Sample {
                mob: true,
                tier,
                height,
                travel: 1,
                water: 0.,
                feet: -0.62 * height,
                ..step(19.95)
            };
            let before = actor.sample(swim(), 16.);
            assert_eq!(before[4], [1., 0., 0., 0.]);
            assert!((before[2][3] - 0.62 * height).abs() < 1e-6);
            let tread = actor.sample(swim(), 100.);
            assert!(tread[5][0] != before[5][0] && tread[0][2] == 0.);
            // A continuous cut preserves the same stroke and position phase.
            let mut next = swim();
            next.room[0] = 0;
            next.local[0] = -19.95;
            let across = actor.sample(next, 33.);
            assert!(across[0][2] > 0. && across[5][0] != tread[5][0]);
            let ice = actor.sample(
                Sample {
                    travel: 4,
                    ..swim()
                },
                16.,
            );
            assert!(ice[4][0] > 0. && ice[4][3] > 0.);
            let mut settled = ice;
            for _ in 0..60 {
                settled = actor.sample(
                    Sample {
                        travel: 4,
                        ..swim()
                    },
                    16.,
                );
            }
            assert!(settled[4][3] > 0.99 && settled[4][0] < 0.01);
            for _ in 0..60 {
                settled = actor.sample(
                    Sample {
                        travel: 0,
                        ..swim()
                    },
                    16.,
                );
            }
            assert!(settled[4].into_iter().all(|weight| weight < 0.01));
        }
    }

    #[test]
    fn mob_strokes_respect_hit_pause_reduced_motion_and_combat() {
        let mut actor = Motion::new("scarab", 100.);
        let mob = || Sample {
            mob: true,
            tier: 1,
            height: 0.9,
            travel: 1,
            ..step(0.)
        };
        let start = actor.sample(mob(), 16.);
        let held = actor.sample(
            Sample {
                held: true,
                hp: 80.,
                ..mob()
            },
            75.,
        );
        assert_eq!(held[5], start[5]);
        assert!(held[3][0] > 0.5);
        let reduced = actor.sample(
            Sample {
                reduced_motion: true,
                ..mob()
            },
            100.,
        );
        assert_eq!(reduced[5][0], start[5][0]);
        let strike = actor.sample(
            Sample {
                swing: 6,
                charge: 0.9,
                ..mob()
            },
            16.,
        );
        assert!(strike[5][0] != reduced[5][0]);
        assert_eq!(strike[1][2], 0.);
        assert!(strike[1][3] > 0.);
        // Mobs never adopt the rider or the player's diving pose.
        let mut invalid = Motion::new("invalid-travel", 100.);
        for travel in [2, 3] {
            let pose = invalid.sample(Sample { travel, ..mob() }, 16.);
            assert_eq!(pose[4], [0.; 4]);
        }
    }

    #[test]
    fn a_hit_holds_the_wrist_and_footfall_while_the_flash_decays() {
        let mut actor = Motion::new("local", 100.);
        actor.sample(
            Sample {
                swing: 6,
                ..step(0.)
            },
            16.,
        );
        let before = actor.sample(
            Sample {
                swing: 5,
                ..step(0.1)
            },
            16.,
        );
        let hit = actor.sample(
            Sample {
                swing: 5,
                hp: 80.,
                held: true,
                ..step(0.1)
            },
            16.,
        );
        assert_eq!(hit[..3], before[..3]);
        assert!(hit[3][0] > 0.5);
        let after = actor.sample(
            Sample {
                swing: 4,
                hp: 80.,
                ..step(0.2)
            },
            16.,
        );
        assert!(after[1][2] > hit[1][2] && after[3][0] < hit[3][0]);
    }

    #[test]
    fn a_blade_that_meets_a_wall_stops_there_and_goes_back() {
        let mut actor = Motion::new("local", 100.);
        let mut swing = |swing, met| {
            let sample = Sample { swing, ..step(0.) };
            let shown = actor.sample(sample, 15.)[1][2];
            actor.met |= met;
            shown
        };
        assert_eq!(swing(6, true), 0.);
        let shown: Vec<f32> = (0..30).map(|_| swing(5, false)).collect();
        let far = shown.iter().copied().fold(0., f32::max);
        assert!((0.5..0.54).contains(&far));
        let rests = shown.iter().filter(|v| **v == far).count();
        assert!((4..7).contains(&rests), "{shown:?}");
        // It never looks like another swing begins.
        assert!(shown.iter().all(|v| *v > 0. || *v == -1.));
        assert!(shown
            .windows(2)
            .all(|w| (w[0] - w[1]).abs() < 0.12 || w[1] == -1.));
        assert_eq!(shown[29], -1.);
        // The next one is free.
        swing(0, false);
        swing(6, false);
        assert!((0..20).any(|_| swing(5, false) > 0.9));
    }
}
