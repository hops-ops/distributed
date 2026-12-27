//! Individual hinges and falling fixtures occupy the 24 scalar channels
//! available to one animated mesh. The shadow pass uses the same pose.
use distributed_game_world::masonry::{cottage, Plan, CELL};
use game_sim::mobpit::{
    city::{self, Building, Damage},
    street::{Fitting, FITTINGS},
    PitRoomContext,
};
use std::f32::consts::{FRAC_PI_2, TAU};

pub(crate) struct Visitor {
    pub at: [f32; 2],
    pub velocity: [f32; 2],
    pub nose: f32,
    pub height: f32,
}

/// A threshold in the room coordinate system. Inward is the direction
/// from the pavement into the building, for both front and rear doors.
#[derive(Clone, Copy)]
pub(crate) struct Opening {
    pub centre: [f32; 3],
    pub inward: [f32; 2],
    pub half: f32,
    pub height: f32,
    pub lintel: usize,
}
impl Opening {
    fn city(b: Building, rear: bool) -> Self {
        let [x, y] = b.entrance(rear);
        let normal = [b.center[0] - x, b.center[1] - y];
        let len = normal[0].hypot(normal[1]);
        Self {
            centre: [x, y, 0.],
            inward: normal.map(|v| v / len),
            half: city::DOOR,
            height: 2.456,
            lintel: usize::from(b.lintel(rear)),
        }
    }
    pub fn cottage(plan: &Plan) -> Option<Self> {
        // Cottage dimensions are in stone cells. Assembled plans are in mm.
        let floor = plan.halls.first()?.from[2];
        if floor != cottage::FLOOR * (CELL * 1e3) as i16 {
            return None;
        }
        let sill = plan
            .seats
            .iter()
            .find(|s| s.at[1..] == [0, 0] && s.size[2] == floor)?;
        let x = f32::from(sill.at[0]) + 0.5 * f32::from(sill.size[0]);
        let y = f32::from(sill.size[1]) * 0.5;
        let (lintel, cap) = plan
            .seats
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let contains = |i: usize, p: f32| {
                    f32::from(s.at[i]) <= p && p < f32::from(s.at[i]) + f32::from(s.size[i])
                };
                s.frame == sill.frame && s.at[2] > floor && contains(0, x) && contains(1, y)
            })
            .min_by_key(|(_, s)| s.at[2])?;
        let plane = &plan.frames[usize::from(sill.frame)];
        let at = |y: f32| plane.place([x * 0.001, y, f32::from(floor) * 0.001]);
        let centre = at(y * 0.001);
        let next = at(y * 0.001 + 1.);
        Some(Self {
            centre,
            inward: [next[0] - centre[0], next[1] - centre[1]],
            half: f32::from(sill.size[0]) * 0.0005,
            height: f32::from(cap.at[2] - floor) * 0.001,
            lintel,
        })
    }
    fn request(self, people: &[Visitor]) -> f32 {
        let [x, y, z] = self.centre;
        for visitor in people {
            if !(z - 1.0..z + self.height).contains(&visitor.height) {
                continue;
            }
            let [px, py] = visitor.at;
            let (dx, dy) = (px - x, py - y);
            let [vx, vy] = visitor.velocity;
            let [nx, ny] = self.inward;
            let approach = dx * vx + dy * vy < -0.1;
            let extra = if approach {
                ((vx * nx + vy * ny).abs() * 0.28).min(1.65)
            } else {
                0.
            };
            if dx.hypot(dy) > 1.58 + visitor.nose + extra
                || (dx * ny - dy * nx).abs() > self.half + 0.25 + visitor.nose * 0.48
            {
                continue;
            }
            return if dx * nx + dy * ny > 0. { -1. } else { 1. };
        }
        0.
    }
}

pub(crate) const COTTAGE: usize = 15;

pub(crate) struct Hinges {
    pub buildings: Vec<Building>,
    pub cottage: Option<Opening>,
    pub header_stands: bool,
    pub centres: [Option<[f32; 3]>; 16],
    falling: [Option<f32>; 8],
    angle: [f32; 16],
    hold: [f32; 16],
}

impl Hinges {
    pub fn new(ctx: &PitRoomContext, damage: &Damage) -> Self {
        let buildings = city::buildings(ctx.seed, (ctx.x, ctx.y));
        let mut centres = [None; 16];
        for &b in &buildings {
            for rear in [false, true] {
                centres[usize::from(b.lot) * 2 + usize::from(rear)] =
                    Some(Opening::city(b, rear).centre);
            }
        }
        Self {
            buildings,
            centres,
            cottage: None,
            header_stands: true,
            falling: std::array::from_fn(|i| damage.fallen(i).map(|_| 3.)),
            angle: [0.; 16],
            hold: [0.; 16],
        }
    }
    pub fn with_cottage(mut self, plan: Option<&Plan>) -> Self {
        if let Some(opening) = plan
            .and_then(Opening::cottage)
            .filter(|_| self.centres[COTTAGE].is_none())
        {
            self.centres[COTTAGE] = Some(opening.centre);
            self.cottage = Some(opening);
        }
        self
    }

    pub fn advance(
        &mut self,
        damage: &Damage,
        people: &[Visitor],
        dt: f32,
        reduced: bool,
    ) -> crate::pose::Uniforms {
        let mut pose = [[0.; 4]; 6];
        for (i, (kind, _, _, _, height)) in FITTINGS.into_iter().enumerate() {
            let Some(yaw) = damage.fallen(i) else {
                self.falling[i] = None;
                continue;
            };
            let elapsed = self.falling[i].get_or_insert(0.);
            *elapsed += dt;
            let t = if reduced {
                4.
            } else {
                *elapsed / (0.23 * height.sqrt() + 0.12)
            };
            // A blow starts the rotation. Gravity accelerates it, followed
            // by a short rebound when the top strikes the pavement.
            let fall = if t < 1. {
                FRAC_PI_2 * (0.31 * t + 0.69 * t * t)
            } else {
                let bounce = (t - 1.) * 7.1;
                let spring = if matches!(kind, Fitting::Bin) {
                    0.39
                } else {
                    0.18
                };
                FRAC_PI_2 - spring * bounce.sin().abs() * (-0.54 * bounce).exp()
            };
            pose[i / 4][i % 4] = (yaw / TAU * 15.).round() * 4. + fall;
        }
        let mut active = [false; 16];
        let mut request = [0.; 16];
        for &b in &self.buildings {
            for rear in [false, true] {
                let i = usize::from(b.lot) * 2 + usize::from(rear);
                active[i] = damage.stands(b.door_id(rear)) && damage.stands(b.lintel(rear));
                request[i] = Opening::city(b, rear).request(people);
            }
        }
        if let Some(cottage) = self.cottage {
            active[COTTAGE] = self.header_stands;
            request[COTTAGE] = cottage.request(people);
        }
        for (i, request) in request.into_iter().enumerate() {
            let slot = &mut pose[2 + i / 4][i % 4];
            if !active[i] {
                if self.centres[i].is_some() {
                    *slot = 8.;
                }
                self.angle[i] = 0.;
                self.hold[i] = 0.;
                continue;
            }
            let angle = &mut self.angle[i];
            let hold = &mut self.hold[i];
            if request != 0. {
                *hold = 0.56;
                if angle.abs() < 0.01 {
                    *angle = 0.01 * request;
                }
            } else {
                *hold = (*hold - dt).max(0.);
            }
            let target = if *hold > 0. {
                angle.signum() * 1.57
            } else {
                0.
            };
            let rate = if *hold > 0. { 11.3 } else { 4.9 };
            *angle += (target - *angle) * (1. - (-rate * dt).exp());
            if angle.abs() < 0.003 {
                *angle = 0.;
            }
            *slot = *angle;
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_real_stone_cottage_door_fits_the_lintel_and_goes_when_the_beam_falls() {
        let ctx = PitRoomContext {
            seed: game_sim::mobpit::DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let movement = game_sim::mobpit::RoomMovement::new(ctx);
        let mut hinges = Hinges::new(&ctx, &Damage::default()).with_cottage(movement.ruin());
        let o = hinges.cottage.unwrap();
        assert_eq!(movement.ruin().unwrap().seats[o.lintel].at[2], 2170);
        assert!((o.half - 0.665).abs() < 0.001 && (o.height - 2.03).abs() < 0.001);
        let [x, y, height] = o.centre;
        let visitor = Visitor {
            at: [x, y],
            velocity: [0.; 2],
            nose: 0.,
            height,
        };
        assert!(hinges.advance(&Damage::default(), &[visitor], 0.10, false)[5][3].abs() > 1.);
        hinges.header_stands = false;
        assert_eq!(
            hinges.advance(&Damage::default(), &[], 0.1, false)[5][3],
            8.
        );
    }

    #[test]
    fn crossing_a_threshold_keeps_both_leaves_open_until_the_visitor_is_clear() {
        let ctx = PitRoomContext {
            seed: game_sim::mobpit::DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let mut damage = Damage::default();
        let mut batch = Hinges::new(&ctx, &damage);
        let b = batch.buildings[0];
        for rear in [false, true] {
            let d = if rear { 1. } else { -1. };
            let step = |offset| Visitor {
                at: b.point(0., (b.depth + offset) * d),
                velocity: [0., 0.],
                nose: 0.,
                height: 0.,
            };
            for _ in 0..18 {
                batch.advance(&damage, &[step(1.)], 0.02, false);
            }
            let slot = usize::from(rear);
            let crossed = batch.advance(&damage, &[step(-0.9)], 0.02, false);
            assert!(crossed[2][slot] > 1.5);
            for _ in 0..120 {
                batch.advance(&damage, &[], 0.02, false);
            }
            assert_eq!(batch.advance(&damage, &[], 0.02, false)[2][slot], 0.);
            for _ in 0..20 {
                batch.advance(&damage, &[step(-0.9)], 0.02, false);
            }
            assert!(batch.advance(&damage, &[], 0.02, false)[2][slot] < -1.5);
            let [x, y] = b.entrance(rear);
            damage.strike(&batch.buildings, [x, y, 1.], 3);
            assert_eq!(batch.advance(&damage, &[], 0.02, false)[2][slot], 8.);
        }
        damage.topple(&batch.buildings, 6, [1., 0.]);
        let first = batch.advance(&damage, &[], 0.03, false)[1][2] % 4.;
        assert!(first > 0. && first < 0.15);
        let mut restored = Hinges::new(&ctx, &damage);
        assert!((restored.advance(&damage, &[], 0.03, false)[1][2] % 4. - FRAC_PI_2).abs() < 0.001);
    }
}
