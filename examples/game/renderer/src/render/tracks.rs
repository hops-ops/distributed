//! Ground contact in world coordinates. A bounded ring of steps survives
//! room handoffs, while the tread shader reads the same physical surfaces.
use super::*;
use crate::ground_steps::{Shoe, Sole, StepClock};
use std::collections::VecDeque;

pub(super) const PRINTS: usize = 128;
const WALKERS: usize = 2 * PRINTS;
const LIFE: f32 = 300.;
const WET_LIFE: f32 = 32.;

/// What stood there, as tread_shape.wgsl knows them.
#[derive(Clone, Copy)]
enum Foot {
    Boot = 0,
    Bare = 1,
    Hoof = 2,
    DogFore = 3,
    CatFore = 4,
    DogHind = 5,
    CatHind = 6,
}

#[derive(Clone, Copy)]
struct Print {
    foot: Foot,
    left: bool,
    at: [f64; 2],
    height: f32,
    heading: f32,
    length: f32,
    wet: bool,
    age: f32,
}

impl Print {
    fn life(self) -> f32 {
        if self.wet {
            WET_LIFE
        } else {
            LIFE
        }
    }
}

#[derive(Default)]
struct Walker {
    clock: StepClock,
    sole: Sole,
    seen: u32,
}

#[derive(Default)]
pub(super) struct Tracks {
    prints: VecDeque<Print>,
    walkers: HashMap<u64, Walker>,
    seed: Option<u32>,
    frame: u32,
    dt: f32,
}

/// A foot pressed down at this exact point on the visible ground.
pub(super) struct Landing {
    pub at: [f32; 3],
    pub length: f32,
    pub dust: f32,
    pub grass: bool,
}

/// Close visible rigs report the rendered heel plant; everything else
/// keeps the distance clock, including first person and distant mobs.
pub(super) enum Gait {
    Distance,
    Posed(Option<Shoe>),
}

impl Landing {
    pub fn apply(
        self,
        env: &mut Environment,
        gpu: &mut GpuApp,
        room: &RoomChunk,
        entity: &Drawn,
        position: Vector3,
        show_dust: bool,
    ) -> Result<(), String> {
        if self.grass {
            env.grass.step(&self, position, entity);
        }
        if self.dust > 0. && show_dust {
            let puff = ruin::Blow {
                at: self.at,
                size: self.dust,
                normal: [0., 0., 1.],
                of: ruin::Hit::Footstep,
                blade: false,
                after: 0.,
                weight: 0.,
            };
            env.dust
                .raise(gpu, room.root, &[puff], env.time, room.ground())?;
        }
        Ok(())
    }
}

fn world(room: &RoomChunk, x: f32, y: f32) -> [f64; 2] {
    [
        f64::from(room.context.x) * f64::from(ROOM_SIZE) + f64::from(x),
        f64::from(room.context.y) * f64::from(ROOM_SIZE) + f64::from(y),
    ]
}

pub(super) fn paved_at(room: &RoomChunk, p: [f32; 2]) -> bool {
    !room.cuts.disturbed(p[0], p[1])
        && (!room.layout.city.is_empty()
            || room
                .settlement
                .as_ref()
                .is_some_and(|plan| plan.roads.covers(p)))
}

/// The rig can stand on a furnished floor or an excavated ledge above
/// terrain. Keep its contact on that support, with no dust or grass on top.
fn support(
    room: &RoomChunk,
    [x, y]: [f32; 2],
    feet: f32,
    posed: bool,
) -> Option<(f32, [f32; 2], bool)> {
    let ground = room.terrain.surface(x, y);
    if !posed {
        return ground.map(|(h, slope)| (h, slope, false));
    }
    let stone = room
        .ruin
        .as_ref()
        .and_then(|r| r.tread([x, y], feet + game_sim::mobpit::STONE_STEP));
    let floor = room
        .shelter(Vector3::new(x.into(), f64::from(feet) + 1., -f64::from(y)))
        .map(|walls| walls[1][2]);
    if let Some(h) = stone
        .into_iter()
        .chain(floor)
        .filter(|h| (*h - feet).abs() <= 0.3)
        .reduce(f32::max)
    {
        if ground.is_none_or(|(bed, _)| bed <= h + 0.02) {
            return Some((h, [0.; 2], true));
        }
    }
    ground.map(|(h, slope)| (h, slope, false))
}

fn sand_at(room: &RoomChunk, p: [f32; 2], dry: f32) -> bool {
    game_sim::mobpit::wonders::sand(&room.context, p, dry) > 0.15
}

impl Tracks {
    pub fn begin(&mut self, seed: u32, dt: f32) {
        if self.seed.replace(seed) != Some(seed) {
            self.prints.clear();
            self.walkers.clear();
        }
        let previous = self.frame;
        self.walkers.retain(|_, walker| walker.seen == previous);
        self.frame = self.frame.wrapping_add(1);
        self.dt = dt.max(0.);
    }

    pub fn actor(
        &mut self,
        entity: &Drawn,
        room: &RoomChunk,
        air: &distributed_game_world::weather::Atmosphere,
        gait: Gait,
    ) -> Option<Landing> {
        use game_sim::mobpit::living::{FOOT, MODE};
        if !matches!(
            entity.kind,
            ActorKind::Player | ActorKind::Resident | ActorKind::Mob
        ) {
            return None;
        }
        let at = world(room, entity.x, entity.y);
        let id = crate::traffic::ground::identity(&entity.k);
        if self.walkers.len() >= WALKERS && !self.walkers.contains_key(&id) {
            return None;
        }
        let walker = self.walkers.entry(id).or_default();
        if walker.seen == self.frame {
            return None;
        }
        walker.seen = self.frame;
        let point = [entity.x, entity.y];
        let level = room.stage_at_feet(point, entity.z);
        let water = game_sim::mobpit::living::WaterContact::decode(entity.ambient);
        let wading = !water.solid && level > entity.z - 0.025;
        let posed = matches!(gait, Gait::Posed(_));
        let grounded = room
            .terrain
            .surface(point[0], point[1])
            .is_some_and(|(h, _)| (entity.z - h).abs() < 0.3)
            || (posed
                && support(room, point, entity.z, true)
                    .is_some_and(|(h, _, _)| (entity.z - h).abs() < 0.3));
        let foot_mode = entity.travel & MODE == FOOT;
        let moving_on_ground = !entity.dead
            && !entity.airborne
            && !entity.held
            && entity.drive == 0
            && entity.vx.hypot(entity.vy) > 0.08
            && foot_mode
            && grounded
            && !(water.solid && level >= entity.z - 0.04);
        let wet = if wading && entity.drive == 0 {
            1.
        } else if air.wetness > 0.25
            && grounded
            && !entity.airborne
            && entity.drive == 0
            && room
                .shelter(Vector3::new(
                    entity.x.into(),
                    entity.z.into(),
                    -f64::from(entity.y),
                ))
                .is_none()
            && !room
                .ruin
                .as_ref()
                .is_some_and(|r| r.shelters([entity.x, entity.y, entity.z]))
        {
            air.wetness
        } else {
            0.
        };
        walker.sole.sample(wet, self.dt);
        let creature = entity.kind == ActorKind::Mob && entity.raider.is_none();
        let (foot, length) = if creature {
            let length = mob_radius(entity.tier) as f32 * 0.62;
            (Foot::Bare, length.clamp(0.3, 0.9))
        } else {
            (Foot::Boot, 0.33)
        };
        let estimated = walker
            .clock
            .advance(at, length * 1.85, self.dt, moving_on_ground);
        let (local, height, heading, left, length) = match gait {
            Gait::Posed(Some(shoe)) if moving_on_ground => (
                [shoe.at[0], shoe.at[1]],
                shoe.at[2],
                shoe.heading,
                shoe.left,
                shoe.length,
            ),
            Gait::Posed(_) => return None,
            Gait::Distance => {
                let step = estimated?;
                let side = if step.left { 1. } else { -1. };
                let (sin, cos) = step.heading.sin_cos();
                let across = length * 0.51 * side;
                let local = [
                    (step.at[0]
                        - f64::from(sin * across)
                        - f64::from(room.context.x) * f64::from(ROOM_SIZE))
                        as f32,
                    (step.at[1] + f64::from(cos * across)
                        - f64::from(room.context.y) * f64::from(ROOM_SIZE))
                        as f32,
                ];
                (
                    local,
                    entity.z,
                    step.heading + 0.13 * side,
                    step.left,
                    length,
                )
            }
        };
        let (h, slope, hard) = support(room, local, height, posed)?;
        let tolerance = if posed { 0.24 } else { 0.45 };
        if (h - height).abs() > tolerance || slope[0].hypot(slope[1]) > 1.1 {
            return None;
        }
        let wet = walker.sole.step();
        let above = h - room.stage_at_feet(local, h);
        if above < -0.025 {
            return None;
        }
        let paved = hard || paved_at(room, local);
        let snow = air.frost > 0.05;
        let loose = !paved && (sand_at(room, local, above) || above < 0.3 || air.wetness > 0.3);
        if wet || snow || loose {
            self.press(Print {
                foot,
                left,
                at: world(room, local[0], local[1]),
                height: h,
                heading,
                length,
                wet: wet && !snow,
                age: 0.,
            });
        }
        // Fine mineral dust comes from dry unpaved ground. Dense living
        // stems catch it, and the damp shore or rain binds it to the soil.
        let cover = room.grass.cover_at(local);
        let dust = if !paved
            && !snow
            && !wet
            && above > 0.3
            && air.wetness.max(air.rain) < 0.2
            && !(creature && entity.tier >= 4)
        {
            let bare = 1. - cover * 0.87;
            (0.27 * length / 0.33 * bare).clamp(0.09, 0.65)
        } else {
            0.
        };
        Some(Landing {
            at: [local[0], local[1], h],
            length,
            dust,
            grass: !paved,
        })
    }

    /// The gait solver supplies an actual landing for each pad. Query the
    /// surface at that pad, which can be in a different room from the chest.
    pub fn companion(
        &mut self,
        pet: &Drawn,
        room: &RoomChunk,
        [x, y, z]: [f32; 3],
        leg: usize,
        air: &distributed_game_world::weather::Atmosphere,
    ) -> bool {
        let Some((ground, _)) = room.terrain.surface(x, y) else {
            return false;
        };
        let dry = ground - room.stage_at_feet([x, y], ground);
        let wet = (0. ..0.3).contains(&dry) || air.wetness > 0.3;
        if (z - ground).abs() > 0.12
            || dry < -0.025
            || (air.frost <= 0.05 && !wet && !sand_at(room, [x, y], dry))
        {
            return false;
        }
        use game_sim::mobpit::companion::{CAT, DOG};
        let (foot, length) = match (pet.pet, leg >= 2) {
            (DOG, false) => (Foot::DogFore, 0.13),
            (CAT, false) => (Foot::CatFore, 0.08),
            (DOG, true) => (Foot::DogHind, 0.13),
            (CAT, true) => (Foot::CatHind, 0.08),
            _ => (Foot::Hoof, 0.16),
        };
        self.press(Print {
            at: world(room, x, y),
            foot,
            height: ground,
            left: leg % 2 == 1,
            heading: pet.face,
            length,
            wet: wet && air.frost <= 0.05,
            age: 0.,
        });
        true
    }

    fn press(&mut self, print: Print) {
        if self.prints.len() == PRINTS {
            self.prints.pop_front();
        }
        self.prints.push_back(print);
    }

    pub fn advance(&mut self, dt: f32) {
        for print in &mut self.prints {
            print.age += dt;
        }
        self.prints.retain(|p| p.age < p.life());
    }

    /// Ground plane position, then encoded elevation and heading, then
    /// foot kind (plus ten for wet), centimetres and fractional freshness.
    pub fn uniforms(&self, origin: Vector3) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.prints.iter().map(move |p| {
            let fresh = 1. - p.age / p.life();
            let heading = (-p.heading / std::f32::consts::TAU).rem_euclid(1.);
            // A margin on each side of the fractional turn avoids a float
            // rounding across the integer boundary at extreme elevations.
            let elevation = (p.height * 8.).round() + 1024.;
            [
                (p.at[0] - origin.x) as f32,
                (-p.at[1] - origin.z) as f32,
                elevation + 0.05 + 0.90 * heading,
                if p.left { -1. } else { 1. }
                    * (100. * f32::from(p.foot as u8 + if p.wet { 10 } else { 0 })
                        + (p.length * 100.).round()
                        + 0.98 * fresh),
            ]
        })
    }
}
