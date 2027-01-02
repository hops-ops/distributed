//! A street population independent of the combat roster. A block seed
//! chooses clothes, build, pace and phase. Start on the replicated world
//! clock. A walker who waits for traffic eases back onto that schedule.
use crate::{
    grid,
    mobpit::{street::Vehicle, PitRoomContext},
    vesper::*,
};

/// A driver's swept footprint in room-local metres. Resolve both axes in
/// chassis space so a turning lorry blocks the crossing with its tail too.
pub struct Traffic {
    origin: [f32; 2],
    axis: [f32; 2],
    size: [f32; 2],
    motion: [f32; 2],
    stopped_taxi: bool,
}

impl Traffic {
    pub fn new(v: Vehicle, vx: f32, vy: f32) -> Self {
        let shape = v.drive.kind().unwrap().chassis();
        Self {
            origin: [v.x, v.y],
            axis: v.drive.axis(),
            size: [shape.half + 0.32, shape.width + 0.32],
            motion: [vx, vy],
            stopped_taxi: v.taxi.is_some() && vx == 0. && vy == 0.,
        }
    }

    fn blocks(&self, w: Walk, pace: f32, horizon: f32) -> bool {
        let dx = w.x - self.origin[0];
        let dy = w.y - self.origin[1];
        let vx = w.vx * pace - self.motion[0];
        let vy = w.vy * pace - self.motion[1];
        let [u, v] = self.axis;
        let mut enter = 0f32;
        let mut exit = horizon;
        for (gap, speed, reach) in [
            (dx * u + dy * v, vx * u + vy * v, self.size[0]),
            (dy * u - dx * v, vy * u - vx * v, self.size[1]),
        ] {
            if speed.abs() < 0.0001 {
                if gap.abs() > reach {
                    return false;
                }
            } else {
                let a = (-reach - gap) / speed;
                let b = (reach - gap) / speed;
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
                if enter > exit {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Person {
    pub look: u32,
    pub gear: u32,
    pub physique: u32,
    seed: u32,
    slot: u32,
    last: f64,
    delay: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Walk {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub yaw: f32,
}

/// The same plate keeps its passengers and their clothes wherever it travels.
/// Generate seats only when a district first lays out its bays.
pub(super) fn waiting(seed: u32, drive: super::Drive) -> u8 {
    use super::{Kind, Seat};
    match drive.id() {
        121..=127 => return 0,
        128 => return Seat::DRIVER.mask() | Seat::REAR_RIGHT.mask(),
        _ => {}
    }
    let pick = grid::hash32(seed ^ (u32::from(drive.id()) * 0x73f451));
    match (drive.kind(), pick % 8) {
        (Some(Kind::Car), 0) => Seat::DRIVER.mask() | Seat::FRONT.mask(),
        (Some(Kind::Car), 1) => Seat::REAR_LEFT.mask(),
        (Some(Kind::Car | Kind::Truck), 2) => Seat::DRIVER.mask(),
        (Some(Kind::Truck), 1) => Seat::FRONT.mask(),
        _ => 0,
    }
}

pub fn passenger(seed: u32, handle: u16) -> Person {
    let key = grid::hash32(seed ^ 0x5eed_4cab ^ u32::from(handle));
    Person::new(key, u32::from(handle))
}

// Bits for the four corners a route visits. The two pavements run
// along opposite axes. Each crosswalk meets two corners.
const CORNERS: [u8; super::incident::RESIDENTS as usize] =
    [1, 2, 4, 8, 1, 4, 2, 8, 1 | 4, 2 | 8, 1 | 2, 4 | 8];

// Keep the main layer distinguishable when a turn changes targets.
// Index jacket swatches by their closest shirt colour in the Vesper
// palette. The brown jacket takes the spare navy slot.
const COAT_TONES: [usize; 8] = [6, 5, 2, 3, 4, 7, 0, 1];

pub fn population(ctx: &PitRoomContext) -> Vec<Person> {
    let district = grid::mix(ctx.seed, 0xcc53, ctx.x, ctx.y);
    let mut worn = [0u8; 8];
    CORNERS
        .iter()
        .enumerate()
        .map(|(slot, &corners)| {
            let mut p = Person::new(grid::hash32(district ^ slot as u32), slot as u32);
            let coat = Kit(p.gear).has(COAT);
            let (word, field) = if coat {
                (&mut p.gear, SHELL)
            } else {
                (&mut p.look, DYE)
            };
            // A crossing meets at most four pavement walkers and
            // three earlier crossings. There is always a free tone.
            let preferred = field.read(*word);
            for i in 0..8 {
                let tint = (preferred + i) % 8;
                let tone = if coat {
                    COAT_TONES[tint as usize]
                } else {
                    tint as usize
                };
                if worn[tone] & corners == 0 {
                    worn[tone] |= corners;
                    *word = field.set(*word, tint);
                    break;
                }
            }
            p
        })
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
            last: f64::NEG_INFINITY,
            delay: 0.,
        }
    }

    /// Do not let late joins put someone inside a car parked across the
    /// zebra stripes. On subsequent frames change only the pace, never snap
    /// a walker to the other side of a vehicle.
    pub fn walk(&mut self, seconds: f64, traffic: &[Traffic]) -> Walk {
        self.step(seconds, traffic, false)
    }

    pub fn step(&mut self, seconds: f64, traffic: &[Traffic], resting: bool) -> Walk {
        let dt = seconds - self.last;
        self.last = seconds;
        if !(0.0..=0.65).contains(&dt) {
            self.delay = 0.;
            for _ in 0..32 {
                let w = self.at(seconds - self.delay);
                if !traffic.iter().any(|v| v.blocks(w, 0., 0.)) {
                    break;
                }
                self.delay += 0.25;
            }
        } else {
            let w = self.at(seconds - dt - self.delay);
            let pace = if resting { 0. } else { self.pace(w, traffic) };
            self.delay += dt * (1. - f64::from(pace));
            if self.delay.abs() < 0.0001 {
                self.delay = 0.;
            }
        }
        let mut w = self.at(seconds - self.delay);
        let pace = if resting { 0. } else { self.pace(w, traffic) };
        w.vx *= pace;
        w.vy *= pace;
        w
    }

    /// A late joiner need only learn how long this walker has waited.
    /// Once in sync, use small corrections to allow smooth sub-tick steps.
    pub fn sync(&mut self, delay: f64, now: f64) {
        let gap = delay - self.delay;
        if !self.last.is_finite() || gap.abs() > 1.6 {
            self.last = now;
            self.delay = delay;
        } else if gap.abs() > 0.05 {
            self.delay += gap.clamp(-0.045, 0.045);
        }
    }

    pub fn delay(&self) -> f64 {
        self.delay
    }

    fn pace(self, w: Walk, traffic: &[Traffic]) -> f32 {
        let recover = 1. + (self.delay as f32 * 0.5).clamp(-0.2, 0.18);
        if w.vx == 0. && w.vy == 0. {
            return 1. + (self.delay as f32).clamp(-0.5, 0.8);
        }
        // Look both ways before stepping off the kerb. If already in
        // a driver's path, clear the lane instead of freezing in it.
        let verge =
            self.slot >= 8 && w.x * w.vx + w.y * w.vy < 0. && w.x.abs().min(w.y.abs()) > 3.35;
        let ahead = if verge { 3.2 } else { 1. };
        if !traffic.iter().any(|v| v.blocks(w, recover, ahead)) {
            return recover;
        }
        if traffic.iter().any(|v| v.blocks(w, 0., ahead)) {
            1.55
        } else if self.slot >= 8
            && !verge
            && traffic
                .iter()
                .any(|v| v.stopped_taxi && v.blocks(w, recover, 1.))
            && !traffic.iter().any(|v| v.blocks(w, -0.85, 0.4))
        {
            // Step back from a cab that has stopped for us part-way
            // through its turn, but only with a clear path behind us.
            -0.85
        } else {
            0.
        }
    }

    fn at(self, seconds: f64) -> Walk {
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
            // Leave shoulder room at the curb for utility poles and bins.
            4.085 + 0.068 * grid::unit(self.seed)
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
    fn car(x: f32, y: f32, vx: f32) -> Traffic {
        let drive = crate::mobpit::street::Drive::new(121, std::f32::consts::PI, 0.);
        Traffic::new(
            Vehicle {
                taxi: None,
                drive,
                x,
                y,
                z: 0.,
                locals: 0,
                dents: 0,
            },
            vx,
            0.,
        )
    }

    #[test]
    fn wait_for_an_approaching_car_then_cross_and_rejoin_the_shared_clock() {
        let mut walker = Person::new(0, 8);
        let mut prior = walker.at(0.);
        for i in 0..=900 {
            let t = f64::from(i) / 30.;
            let moving = car(18. - 8. * t as f32, -1.8, -8.);
            let w = walker.walk(t, std::slice::from_ref(&moving));
            assert!(!moving.blocks(w, 0., 0.));
            assert!((w.y - prior.y).abs() < 0.08);
            if t <= 1. {
                assert_eq!((w.y, w.vy), (-3.69, 0.));
            }
            if i == 220 {
                assert!(w.y > 0.);
            }
            prior = w;
        }
        assert!(walker.delay.abs() < 0.01);
    }

    #[test]
    fn a_parked_vehicle_can_block_a_crossing_even_on_a_late_join() {
        let mut walker = Person::new(0, 8);
        let parked = car(4.731, 0., 0.);
        for i in 0..=120 {
            let w = walker.walk(4. + f64::from(i) / 30., std::slice::from_ref(&parked));
            assert!(!parked.blocks(w, 0., 0.));
            assert_eq!(w.vy, 0.);
        }
        for i in 1..=150 {
            walker.walk(8. + f64::from(i) / 30., &[]);
        }
        assert!(walker.walk(13., &[]).y > 1.);
    }

    #[test]
    fn each_corner_has_four_distinct_targets_without_changing_their_paths() {
        for seed in [crate::mobpit::DEFAULT_SEED, 0, 1, 7, 31, 83] {
            let ctx = PitRoomContext {
                seed,
                x: 20,
                y: -60,
            };
            let district = grid::mix(seed, 0xcc53, ctx.x, ctx.y);
            let people = population(&ctx);
            for routes in [[0, 4, 8, 10], [1, 6, 9, 10], [2, 5, 8, 11], [3, 7, 9, 11]] {
                let mut tones = std::collections::HashSet::new();
                for i in routes {
                    let p = people[i];
                    let mut original = Person::new(grid::hash32(district ^ p.slot), p.slot);
                    let tone = if Kit(p.gear).has(COAT) {
                        original.gear = SHELL.set(original.gear, SHELL.read(p.gear));
                        COAT_TONES[SHELL.read(p.gear) as usize]
                    } else {
                        original.look = DYE.set(original.look, DYE.read(p.look));
                        DYE.read(p.look) as usize
                    };
                    assert_eq!(p, original);
                    assert!(
                        tones.insert(tone),
                        "two targets share a colour at {routes:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_same_block_has_the_same_unarmed_neighbours_on_both_browsers() {
        let ctx = PitRoomContext {
            seed: crate::mobpit::DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let people = population(&ctx);
        assert_eq!(people, population(&ctx));
        assert_eq!(people.len(), 12);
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
