//! Footprints in loose ground. A bounded ring of steps in world coordinates;
//! the ground shader presses each one into the sand or snow.
use super::*;
use std::collections::VecDeque;

pub(super) const PRINTS: usize = 128;
/// Seconds until wind has filled a print in.
const LIFE: f32 = 300.;

/// What stood there, as tread.wgsl knows them.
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
    heading: f32,
    length: f32,
    age: f32,
}

struct Walker {
    at: [f64; 2],
    left: bool,
}

#[derive(Default)]
pub(super) struct Tracks {
    prints: VecDeque<Print>,
    walkers: HashMap<String, Walker>,
}

/// Whether this actor stands on dune sand or on wet earth.
pub(super) fn loose(room: &RoomChunk, entity: &Drawn, rain: f32) -> bool {
    room.terrain
        .surface(entity.x, entity.y)
        .is_some_and(|(h, _)| loose_at(room, [entity.x, entity.y], h, rain))
}

fn loose_at(room: &RoomChunk, xy: [f32; 2], h: f32, rain: f32) -> bool {
    let dry = -crate::hydrology::water_depth(h);
    (0. ..0.3).contains(&dry)
        || rain > 0.3
        || game_sim::mobpit::wonders::sand(&room.context, xy, dry) > 0.15
}

fn world(room: &RoomChunk, x: f32, y: f32) -> [f64; 2] {
    [
        f64::from(room.context.x) * f64::from(ROOM_SIZE) + f64::from(x),
        f64::from(room.context.y) * f64::from(ROOM_SIZE) + f64::from(y),
    ]
}

impl Tracks {
    pub fn actor(&mut self, entity: &Drawn, room: &RoomChunk) {
        use game_sim::mobpit::living::{FOOT, MODE};
        let grounded = room
            .terrain
            .surface(entity.x, entity.y)
            .is_some_and(|(h, _)| (entity.z - h).abs() < 0.3);
        if entity.dead || entity.airborne || entity.travel & MODE != FOOT || !grounded {
            return;
        }
        let (foot, length) = if entity.kind == ActorKind::Mob {
            let length = mob_radius(entity.tier) as f32 * 0.62;
            (Foot::Bare, length.clamp(0.3, 0.9))
        } else {
            (Foot::Boot, 0.33)
        };
        let at = world(room, entity.x, entity.y);
        let Some(walker) = self.walkers.get_mut(&entity.k) else {
            self.walkers
                .insert(entity.k.clone(), Walker { at, left: false });
            return;
        };
        let [dx, dy] = [at[0] - walker.at[0], at[1] - walker.at[1]];
        let gone = dx.hypot(dy);
        let stride = f64::from(length) * 2.1;
        if gone < stride {
            return;
        }
        walker.at = at;
        // A respawn or a teleport is not a step.
        if gone > stride * 4. {
            return;
        }
        walker.left = !walker.left;
        let left = walker.left;
        let side = if left { 1. } else { -1. };
        let aside = f64::from(length) * 0.36 * side / gone;
        self.press(Print {
            foot,
            left,
            at: [at[0] - dy * aside, at[1] + dx * aside],
            // Toes turn out a little.
            heading: dy.atan2(dx) as f32 + 0.13 * side as f32,
            length,
            age: 0.,
        });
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
        if (z - ground).abs() > 0.12
            || (air.frost <= 0.05 && !loose_at(room, [x, y], ground, air.wetness))
        {
            return false;
        }
        // Size of the patch sampled by foot_edge in tread.wgsl. Each
        // footprint sits inside it with room for the raised edge.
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
            left: leg % 2 == 1,
            heading: pet.face,
            length,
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
        while self.prints.front().is_some_and(|p| p.age >= LIFE) {
            self.prints.pop_front();
        }
        // Actors come and go; the ones still here start over within a step.
        if self.walkers.len() > 2 * PRINTS {
            self.walkers.clear();
        }
    }

    /// Position on the ground plane, heading, then 100 for each kind of foot
    /// before this one plus its length in centimetres plus how fresh it is,
    /// negative for a left one.
    pub fn uniforms(&self, origin: Vector3) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.prints.iter().map(move |p| {
            let fresh = 1. - p.age / LIFE;
            [
                (p.at[0] - origin.x) as f32,
                (-p.at[1] - origin.z) as f32,
                -p.heading,
                if p.left { -1. } else { 1. }
                    * (100. * f32::from(p.foot as u8) + (p.length * 100.).round() + 0.98 * fresh),
            ]
        })
    }
}
