//! How the stones of a guardian fall when nothing holds them together any more.
//! Each is a box that drops, knocks into the others, rolls and comes to rest. It
//! is only for the eye: nobody collides with them.
use game_sim::grid::{hash32, unit};
use glam::{vec3, Quat, Vec3};

/// The step of the clock (s).
const STEP: f32 = 1. / 120.;
const GRAVITY: f32 = 9.81;
/// What is left of a drop when it bounces, and how much a stone grips the ground.
const BOUNCE: f32 = 0.18;
const GRIP: f32 = 0.65;

pub(crate) struct Stone {
    pub at: Vec3,
    pub turn: Quat,
    pub half: Vec3,
    goes: Vec3,
    spins: Vec3,
    /// Whether another one is under it.
    held: bool,
    /// Whether it hit the ground yet.
    landed: bool,
    /// Whether it is in water.
    wet: bool,
    /// For how long it has lain still (s).
    still: f32,
}

/// Where one first hit the ground or the water, and how fast (m/s).
pub(crate) struct Knock {
    pub at: Vec3,
    pub speed: f32,
    /// About how large it is, if it fell into water (m).
    pub splash: Option<f32>,
}

pub(crate) struct Tumble {
    pub stones: Vec<Stone>,
    left: f32,
    age: f32,
}

impl Tumble {
    /// `boxes` have the ends of each stone of one that stood at `place`, turned by
    /// `turn`, and `push` is what the last blow gave them (m/s).
    pub fn new(boxes: &[[Vec3; 2]], place: Vec3, turn: Quat, push: Vec3, seed: u32) -> Self {
        let stone = |(i, [lo, hi]): (usize, &[Vec3; 2])| {
            let roll = |k: u32| 2. * unit(hash32(seed ^ hash32(i as u32 * 8 + k))) - 1.;
            let any = |k| vec3(roll(k), roll(k + 1), roll(k + 2));
            let at = turn * (0.5 * (*lo + *hi));
            let out = at.with_y(0.).normalize_or_zero();
            Stone {
                at: place + at,
                turn,
                half: 0.5 * (*hi - *lo),
                // Those further up get more of the blow.
                goes: (push + 0.8 * out) * at.y.min(1.5) + 0.4 * any(0),
                spins: 2.4 * any(3) + 1.5 * Vec3::Y.cross(push + out),
                held: false,
                landed: false,
                wet: false,
                still: 0.,
            }
        };
        Self {
            stones: boxes.iter().enumerate().map(stone).collect(),
            left: 0.,
            age: 0.,
        }
    }

    pub fn rests(&self) -> bool {
        self.stones.iter().all(Stone::rests)
    }

    /// Goes on for `dt` seconds, over ground of that height at `x` and `z`, and
    /// water that stands up to that.
    pub fn advance(
        &mut self,
        dt: f32,
        ground: impl Fn(f32, f32) -> f32,
        water: impl Fn(f32, f32) -> f32,
    ) -> Vec<Knock> {
        let mut knocks = Vec::new();
        self.left += dt;
        while self.left > STEP && !self.rests() {
            self.left -= STEP;
            self.age += STEP;
            // None of them rocks for ever.
            let tired = 1. + (self.age - 2.).max(0.);
            self.part();
            for stone in self.stones.iter_mut().filter(|s| !s.rests()) {
                let [x, _, z] = stone.at.to_array();
                let (floor, level) = (ground(x, z), water(x, z));
                if !stone.wet && level > floor + 0.035 {
                    knocks.extend(stone.dip(level));
                }
                knocks.extend(stone.fall(floor, tired));
            }
        }
        knocks
    }

    /// Two stones are not in one place.
    fn part(&mut self) {
        for i in 1..self.stones.len() {
            let (before, rest) = self.stones.split_at_mut(i);
            let b = &mut rest[0];
            for a in before {
                let away = b.at - a.at;
                let room = a.size() + b.size() - away.length();
                if room <= 0. || (a.rests() && b.rests()) {
                    continue;
                }
                let n = away.normalize_or(Vec3::Y);
                a.held |= n.y < -0.4;
                b.held |= n.y > 0.4;
                // What lies still stays where it is.
                let share = match (a.rests(), b.rests()) {
                    (true, _) => 0.,
                    (_, true) => 1.,
                    _ => b.weight() / (a.weight() + b.weight()),
                };
                let meet = (a.goes - b.goes).dot(n).max(0.) + (room * 2.).min(0.2);
                for (stone, much) in [(&mut *a, -(share)), (&mut *b, 1. - share)] {
                    stone.goes += much * meet * n;
                    stone.at += much * (0.1 * room).min(0.002) * n;
                }
            }
        }
    }
}

impl Stone {
    fn rests(&self) -> bool {
        self.still > 0.3
    }

    /// About how far it reaches in all directions (m).
    fn size(&self) -> f32 {
        0.8 * self.half.element_product().cbrt()
    }

    fn weight(&self) -> f32 {
        self.half.element_product()
    }

    /// Maybe falls into water that stands up to `level`.
    fn dip(&mut self, level: f32) -> Option<Knock> {
        let size = self.size();
        self.wet = self.at.y - size < level;
        (self.wet && self.goes.y < -0.6).then(|| Knock {
            at: self.at.with_y(level),
            speed: -self.goes.y,
            splash: Some(size),
        })
    }

    fn fall(&mut self, floor: f32, tired: f32) -> Option<Knock> {
        self.goes.y -= GRAVITY * STEP;
        self.at += self.goes * STEP;
        self.turn = (Quat::from_scaled_axis(self.spins * STEP) * self.turn).normalize();
        // How hard it is to turn, for a stone that weighs 1.
        let lazy = 0.22 * self.half.length_squared();
        let (mut deep, mut knock) = (0_f32, None::<Knock>);
        for k in 0..8 {
            let side = |bit: i32| if k & bit == 0 { -0.88 } else { 0.88 };
            let arm = self.turn * (self.half * vec3(side(1), side(2), side(4)));
            let under = floor - self.at.y - arm.y;
            if under <= 0. {
                continue;
            }
            deep = deep.max(under);
            let speed = self.goes + self.spins.cross(arm);
            if speed.y >= 0. {
                continue;
            }
            let give = |way: Vec3| 1. / (1. + arm.cross(way).length_squared() / lazy);
            let bounce = if speed.y < -0.6 { BOUNCE } else { 0. };
            let up = -(1. + bounce) * speed.y * give(Vec3::Y);
            let slide = speed.with_y(0.);
            let way = slide.normalize_or_zero();
            let hold = (slide.length() * give(way)).min(GRIP * up);
            let push = up * Vec3::Y - hold * way;
            self.goes += push;
            self.spins += arm.cross(push) / lazy;
            if knock.as_ref().is_none_or(|k| k.speed < -speed.y) {
                knock = Some(Knock {
                    at: self.at + arm,
                    speed: -speed.y,
                    splash: None,
                });
            }
        }
        self.at.y += 0.6 * deep;
        let lies = std::mem::take(&mut self.held) || deep > 0.;
        if lies {
            // Its corners dig in.
            self.spins *= 1. - 6. * tired * STEP;
            self.goes *= vec3(1. - 3. * tired * STEP, 1., 1. - 3. * tired * STEP);
        }
        let slow = lies && self.goes.length() < 0.2 && self.spins.length() < 0.6;
        self.still = if slow { self.still + STEP } else { 0. };
        let first = !self.landed;
        self.landed |= knock.is_some();
        // There is no dust under water.
        knock.filter(|_| first && !self.wet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_guardian_comes_to_rest_on_the_ground() {
        for tier in 1..=4 {
            for seed in 0..12 {
                let boxes = crate::guardian::build(tier, 2).lumps;
                let mut fall = Tumble::new(
                    &boxes,
                    Vec3::ZERO,
                    Quat::IDENTITY,
                    vec3(0.8, 0.3, 0.2),
                    seed,
                );
                let slope = |x: f32, z: f32| 0.1 * x - 0.05 * z;
                let mut knocks = 0;
                for _ in 0..480 {
                    for knock in fall.advance(1. / 60., slope, |_, _| -9.) {
                        knocks += 1;
                        // A stone feels the height of the slope under its middle.
                        let over = knock.at.y - slope(knock.at.x, knock.at.z);
                        assert!(over.abs() < 0.2, "its dust rises at {over}");
                    }
                }
                assert!(fall.rests(), "tier {tier}, seed {seed}");
                // One may lie on others.
                assert!(knocks <= boxes.len() && knocks + 3 > boxes.len());
                for stone in &fall.stones {
                    let over = stone.at.y - slope(stone.at.x, stone.at.z);
                    let thin = stone.half.min_element();
                    let high = stone.half.length();
                    assert!(
                        over > 0.6 * thin && over < 1.1 * high,
                        "tier {tier}, seed {seed}: {over} of {:?}",
                        stone.half
                    );
                    assert!(stone.at.with_y(0.).length() < 5.);
                }
            }
        }
    }

    #[test]
    fn what_falls_into_water_splashes_once_and_raises_no_dust() {
        // The water goes up to its knees.
        let (level, boxes) = (0.5, crate::guardian::build(2, 2).lumps);
        let mut fall = Tumble::new(&boxes, Vec3::ZERO, Quat::IDENTITY, vec3(0.8, 0.3, 0.2), 1);
        let above = |s: &&Stone| s.at.y - s.size() > level;
        let dry = fall.stones.iter().filter(above).count();
        let knocks: Vec<_> = (0..480)
            .flat_map(|_| fall.advance(1. / 60., |_, _| 0., |_, _| level))
            .collect();
        assert!(knocks.iter().all(|k| k.splash.is_some() && k.at.y == level));
        assert!(
            knocks.len() > 5 && knocks.len() <= dry,
            "{} of {dry}",
            knocks.len()
        );
    }
}
