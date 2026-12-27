//! Footprints in loose ground. A bounded ring of steps in world coordinates;
//! the ground shader presses each one into the sand or snow.
use super::*;
use std::collections::VecDeque;

pub(super) const PRINTS: usize = 64;
/// Seconds until wind has filled a print in.
const LIFE: f32 = 40.;

#[derive(Clone, Copy)]
struct Print {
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

/// Whether this actor stands on dune sand.
pub(super) fn loose(room: &RoomChunk, entity: &Drawn) -> bool {
    room.terrain
        .surface(entity.x, entity.y)
        .is_some_and(|(h, _)| {
            let dry = -crate::hydrology::water_depth(h);
            game_sim::mobpit::wonders::sand(&room.context, [entity.x, entity.y], dry) > 0.15
        })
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
        // Under 25 cm is reserved for pads and split hooves in soil.wgsl.
        let length = if entity.kind == ActorKind::Companion {
            match entity.pet {
                game_sim::mobpit::companion::CAT => 0.10,
                game_sim::mobpit::companion::DOG => 0.16,
                _ => 0.18,
            }
        } else if entity.kind == ActorKind::Mob {
            (mob_radius(entity.tier) as f32 * 0.62).clamp(0.3, 0.9)
        } else {
            0.36
        };
        let at = [
            f64::from(room.context.x) * f64::from(ROOM_SIZE) + f64::from(entity.x),
            f64::from(room.context.y) * f64::from(ROOM_SIZE) + f64::from(entity.y),
        ];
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
        let side = if walker.left { 1. } else { -1. };
        let aside = f64::from(length) * 0.36 * side / gone;
        if self.prints.len() == PRINTS {
            self.prints.pop_front();
        }
        self.prints.push_back(Print {
            at: [at[0] - dy * aside, at[1] + dx * aside],
            // Toes turn out a little.
            heading: dy.atan2(dx) as f32 + 0.13 * side as f32,
            length,
            age: 0.,
        });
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

    /// Position on the ground plane, heading, then length in centimetres with
    /// the freshness as its fraction.
    pub fn uniforms(&self, origin: Vector3) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.prints.iter().map(move |p| {
            let fresh = 1. - p.age / LIFE;
            [
                (p.at[0] - origin.x) as f32,
                (-p.at[1] - origin.z) as f32,
                -p.heading,
                (p.length * 100.).floor() + 0.98 * fresh,
            ]
        })
    }
}
