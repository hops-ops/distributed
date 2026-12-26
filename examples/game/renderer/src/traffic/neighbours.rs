//! A street population independent of the combat roster. A block seed
//! chooses clothes, build, pace and phase. The replicated world clock keeps
//! the same person at the same crossing on a late join, with no agent rows.
use game_sim::{grid, mobpit::PitRoomContext, vesper::*};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Person {
    pub look: u32,
    pub gear: u32,
    pub physique: u32,
    seed: u32,
    slot: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Walk {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub yaw: f32,
}

pub(crate) fn population(ctx: &PitRoomContext) -> Vec<Person> {
    let district = grid::mix(ctx.seed, 0xcc53, ctx.x, ctx.y);
    let count = 10 + district % 3;
    (0..count)
        .map(|slot| Person::new(grid::hash32(district ^ slot), slot))
        .collect()
}

impl Person {
    fn new(seed: u32, slot: u32) -> Self {
        let mut word = seed;
        let mut pick = |size| {
            word = grid::hash32(word.wrapping_add(0x9e37_79b9));
            word % size
        };
        let frame = pick(2);
        let mut look = 0;
        for (field, value) in [
            (FRAME, frame),
            (HAIR, pick(8)),
            (BEARD, (1 - frame) * pick(2)),
            (SKIN, pick(8)),
            (HAIR_COLOR, pick(8)),
            (EYES, pick(8)),
            (HEIGHT, pick(7)),
            (BUILD, pick(8)),
            (FACE, pick(8)),
            (NOSE, pick(8)),
            (DYE, pick(8)),
            (TRIM, pick(8)),
        ] {
            look = field.set(look, value);
        }
        let mut gear = 0;
        // No weapons, loot, stat grants or paid slots. Jeans, cargos and
        // joggers under T-shirts, thermals, hoodies and short jackets.
        for (field, value) in [
            (HAIR_BANK, pick(2)),
            (SHIRT, 1 + pick(5)),
            (LEGS, 1 + pick(6)),
            (FEET, [1, 3, 4, 5, 6, 7][pick(6) as usize]),
            (COAT, [0, 0, 0, 2, 3, 4, 5, 6][pick(8) as usize]),
            (NECK, [0, 0, 0, 2, 3][pick(5) as usize]),
            (WAIST, if pick(4) == 0 { 2 } else { 0 }),
            (SHELL, pick(8)),
            (GLASSES, [0, 0, 0, 0, 1, 2][pick(6) as usize]),
        ] {
            gear = field.set(gear, value);
        }
        // Vesper's sliders are signed four-bit values. Correlate the
        // measurements a little and prefer the middle of each range.
        let build = BUILD.read(look) as i32 / 2 - 2;
        let physique = PHYSIQUE.iter().fold(0, |body, field| {
            let delta = pick(5) as i32 - pick(5) as i32 + build;
            field.set(body, delta as u32 & 15)
        });
        Self {
            look,
            gear,
            physique,
            seed,
            slot,
        }
    }

    pub fn at(self, seconds: f64) -> Walk {
        let s = self.slot;
        let velocity = 0.943 + 0.521 * grid::unit(self.seed);
        let wait = 1.6 + f64::from(grid::unit(grid::hash32(self.seed))) * 3.1;
        let across = s >= 8;
        let (from, to) = if across {
            (-3.69, 3.69)
        } else {
            (if s == 3 { 7.37 } else { 5.79 }, 16.49)
        };
        let duration = f64::from(to - from) / f64::from(velocity);
        let leg = duration + wait;
        let t = (seconds + self.seed as f64 * 0.000125).rem_euclid(leg * 2.);
        let inbound = t >= leg;
        let phase = t % leg;
        let f = (phase / duration).min(1.) as f32;
        let along = if inbound {
            to + (from - to) * f
        } else {
            from + (to - from) * f
        };
        let dir = if inbound { -1f32 } else { 1. };
        let v = if phase < duration { dir * velocity } else { 0. };
        let front = if s & 2 == 0 { 1. } else { -1. };
        let side = if s & 1 == 0 { 1. } else { -1. };
        let offset = if across {
            4.731
        } else {
            3.652 + 0.086 * grid::unit(self.seed)
        };
        let axis = if s < 8 { s >= 4 } else { s & 2 != 0 };
        let swap = |a, b| if axis { [a, b] } else { [b, a] };
        let [x, y] = swap(along * front, offset * side);
        let [vx, vy] = swap(v * front, 0.);
        let [fx, fy] = swap(dir * front, 0.);
        let mut yaw = fy.atan2(fx);
        if phase > duration {
            // Pause and look in a window or check the road before turning.
            let k = ((phase - duration) / wait) as f32;
            let turn = if axis { side * front } else { -side * front };
            yaw += turn * dir * std::f32::consts::PI * (k * k * (3. - 2. * k));
        }
        Walk { x, y, vx, vy, yaw }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_same_block_has_the_same_unarmed_neighbours_on_both_browsers() {
        let ctx = PitRoomContext {
            seed: game_sim::mobpit::DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let people = population(&ctx);
        assert_eq!(people, population(&ctx));
        assert!(people.len() >= 10);
        let mut outfits = std::collections::HashSet::new();
        for p in people {
            assert!(allowed(p.look, p.gear, 0));
            let kit = Kit(p.gear);
            assert!(kit.has(SHIRT) && kit.has(LEGS) && kit.has(FEET));
            assert!(!kit.has(SWORD) && !kit.has(SHIELD));
            assert!(outfits.insert((p.look, p.gear)));
            let mut prior = p.at(1_800_000_000.);
            for i in 1..1100 {
                let w = p.at(1_800_000_000. + i as f64 / 30.);
                assert!((prior.x - w.x).hypot(prior.y - w.y) < 0.051);
                assert!(w.yaw.is_finite() && w.vx.hypot(w.vy) < 1.5);
                let (lane, dist) = (w.x.abs().min(w.y.abs()), w.x.abs().max(w.y.abs()));
                assert!(lane >= 3.6 || (dist - 4.731).abs() < 0.01);
                prior = w;
            }
        }
    }
}
