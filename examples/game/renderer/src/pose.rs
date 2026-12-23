//! Authoritative state sampled into a continuous local animation pose. The
//! gait clock measures ground distance across room cuts, not frame count.
use game_sim::mobpit::{drainage::BASIN, ROOM_SIZE};

pub(crate) type Uniforms = [[f32; 4]; 4];

pub(crate) struct Motion {
    last: Option<[f64; 2]>,
    stride: f32,
    movement: f32,
    phase: f32,
    clock: f32,
    dead: f32,
    jump: f32,
    previous_swing: u8,
    swing: f32,
    charge: f32,
    hp: f32,
    flash: f32,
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
            stride: 0.,
            movement: 0.,
            phase,
            clock: 0.,
            dead: 0.,
            jump: 0.,
            swing: -1.,
            previous_swing: 0,
            charge: 0.,
            hp,
            flash: 0.,
        }
    }

    pub fn sample(&mut self, s: Sample, dt_ms: f64) -> Uniforms {
        let dt = (dt_ms.clamp(0., 100.) * 0.001) as f32;
        let now = std::array::from_fn(|i| {
            f64::from(s.room[i]) * f64::from(ROOM_SIZE) + f64::from(s.local[i])
        });
        let travel = self
            .last
            .replace(now)
            .map_or(0., |[x, y]| (now[0] - x).hypot(now[1] - y) as f32);
        if s.hp < self.hp {
            self.flash = (0.46 + (self.hp - s.hp) / 45.).min(1.);
        } else {
            self.flash *= (-dt * 23.).exp();
        }
        self.hp = s.hp;
        if !s.held {
            self.clock += dt;
            // Reject corrections and respawns. Avoid pumping the torso with
            // the 30 Hz network staircase between interpolated frames.
            let travel = if travel < 0.75 && !s.airborne {
                travel.min(dt * 10.)
            } else {
                0.
            };
            let pace = (travel / (dt * 3.).max(0.001)).min(1.);
            self.movement += (pace - self.movement) * (1. - (-dt * 13.).exp());
            self.stride =
                (self.stride + travel * (4.8 / s.height).clamp(2., 4.1)) % std::f32::consts::TAU;
            self.dead = if s.dead {
                (self.dead + dt * 3.35).min(1.)
            } else {
                0.
            };
            self.jump += (f32::from(s.airborne) - self.jump) * (1. - (-dt * 18.).exp());
            if s.swing > self.previous_swing || (s.mob && self.charge > 0.68 && s.charge == 0.) {
                self.swing = 0.;
            } else if self.swing >= 0. {
                self.swing += dt / if s.mob { 0.29 } else { 0.225 };
                if self.swing >= 1. {
                    self.swing = -1.;
                }
            }
            self.charge += (s.charge - self.charge) * (1. - (-dt * 29.).exp());
            self.previous_swing = s.swing;
        }
        [
            [self.clock, self.stride, self.movement, s.height],
            [f32::from(s.mob), f32::from(s.tier), self.swing, self.charge],
            [
                self.jump,
                self.dead,
                self.phase,
                BASIN.depth_above(s.feet).clamp(0., BASIN.depth),
            ],
            [self.flash, s.feet, BASIN.level(), 0.],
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
        }
    }

    #[test]
    fn feet_keep_their_stride_and_depth_through_a_flooded_cut() {
        let mut actor = Motion::new("local", 100.);
        actor.sample(step(19.95), 33.);
        let mut next = step(-19.95);
        next.room[0] = 0;
        let v = actor.sample(next, 33.);
        assert!((v[0][1] - 0.1 * 4.8 / 1.8).abs() < 1e-5);
        assert!((v[2][3] - 0.52).abs() < 1e-5);
        assert_eq!(actor.sample(step(0.), 33.)[0][1], v[0][1]);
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
}
