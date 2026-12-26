//! Reconstruct the path taken by a fire between coarse fuel observations.
//! This is a presentation clock only. It can never ignite an unreported cell
//! or extend its lifetime. One sample represents a square metre of fuel.
use crate::ecology::woodland::Scar;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

mod release;
pub use release::Authority;
use release::Emission;

pub const SIDE: usize = 4;
pub const SAMPLES: usize = SIDE * SIDE;
/// Signed world coordinates in four-metre fuel cells, independent of the eye.
pub type Key = [i64; 2];

#[derive(Clone, Copy)]
pub struct Fuel {
    /// Row-major, positive east and north. Nonfinite samples are firebreaks.
    pub bed: [f32; SAMPLES],
    /// Ignition point in metres from the southwest corner of this cell.
    pub anchor: [f32; 2],
    pub wind: [f32; 2],
    pub scar: Scar,
}

const ATTACK: f32 = 0.24;
const UNREACHED: f32 = f32::NEG_INFINITY;
const DIRECTIONS: [[i32; 2]; 4] = [[-1, 0], [1, 0], [0, -1], [0, 1]];

pub fn offset(index: usize) -> [f32; 2] {
    [(index % SIDE) as f32 + 0.5, (index / SIDE) as f32 + 0.5]
}

fn neighbor(key: Key, i: usize, [dx, dy]: [i32; 2]) -> (Key, usize) {
    let n = SIDE as i32;
    let x = i as i32 % n + dx;
    let y = i as i32 / n + dy;
    let adjacent = [
        key[0] + x.div_euclid(n) as i64,
        key[1] + y.div_euclid(n) as i64,
    ];
    (adjacent, (x.rem_euclid(n) + n * y.rem_euclid(n)) as usize)
}

fn connected(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.2
}

pub struct Patch {
    pub bed: [f32; SAMPLES],
    source: usize,
    wind: [f32; 2],
    scar: Scar,
    /// Already burnt ground survives a second ignition.
    residue: [f32; SAMPLES],
    /// Time since arrival. Negative times are scheduled ignitions.
    age: [f32; SAMPLES],
    fresh: bool,
    emission: Option<Box<Emission>>,
}

impl Patch {
    /// Zero heat until the front reaches the ignition site, including
    /// when the anchor sits several metres ahead of an incoming edge.
    pub fn source_heat(&self) -> f32 {
        self.sample(self.source).heat
    }

    pub fn sample(&self, i: usize) -> Scar {
        if let Some(emission) = &self.emission {
            let s = emission.sites[i];
            return Scar {
                heat: s.heat,
                char: s.char,
            };
        }
        let t = (self.age[i] / ATTACK).clamp(0., 1.);
        let burn = t * t * (3. - 2. * t);
        Scar {
            heat: self.scar.heat * burn,
            char: self.residue[i].max(self.scar.char * burn),
        }
    }

    /// Interpolated air and fuel signals for negotiated one-metre observations.
    pub fn emission(&self, i: usize) -> Option<crate::ecology::woodland::FireSample> {
        self.emission.as_ref().map(|p| p.sites[i])
    }

    /// The root and previous power of a newly extinguished hot pocket.
    /// This is a one-frame condensation cue, independent of the gas field.
    pub fn quench_contact(&self) -> Option<(usize, f32)> {
        self.emission.as_ref()?.quench
    }

    pub fn wind(&self) -> [f32; 2] {
        self.wind
    }

    fn delay_ms(&self, i: usize, direction: [i32; 2]) -> u32 {
        // A ragged front moves faster downwind. Time is quantized only for
        // the shortest-path calculation, never for the rendered envelope.
        let wind = self.wind[0] * direction[0] as f32 + self.wind[1] * direction[1] as f32;
        let variation = (i * 29 + self.source * 13) % 47;
        (118. - 45. * (wind / 7.).clamp(-1., 1.)) as u32 + variation as u32
    }
}

type Arrival = Reverse<(u32, Key, usize)>;

#[derive(Default)]
pub struct Fireline {
    seed: Option<u32>,
    prior: HashMap<Key, Patch>,
    current: HashMap<Key, Patch>,
    fresh: Vec<Key>,
    queue: BinaryHeap<Arrival>,
    dt: f32,
}

impl Fireline {
    /// Begin a complete observation of the resident window.
    pub fn begin(&mut self, seed: u32, dt: f32) {
        std::mem::swap(&mut self.current, &mut self.prior);
        self.current.clear();
        if self.seed.replace(seed) != Some(seed) {
            self.prior.clear();
        }
        self.fresh.clear();
        self.dt = dt.clamp(0., 0.1);
    }

    pub fn observe(&mut self, key: Key, fuel: Fuel) {
        let Fuel {
            bed,
            anchor,
            wind,
            mut scar,
        } = fuel;
        let Some(source) = (0..SAMPLES)
            .filter(|&i| bed[i].is_finite())
            .min_by(|&a, &b| {
                let distance = |i| {
                    let p = offset(i);
                    (p[0] - anchor[0]).powi(2) + (p[1] - anchor[1]).powi(2)
                };
                distance(a).total_cmp(&distance(b))
            })
        else {
            return;
        };
        let old = self.prior.get(&key).filter(|p| p.emission.is_none());
        let hot = scar.heat > 0.;
        // All nonfinite heights denote the same break. In particular a
        // persistent NaN must not reset the arrival schedule each frame.
        let fresh = hot
            && old.is_none_or(|p| {
                p.scar.heat <= 0.
                    || p.bed
                        .iter()
                        .zip(&bed)
                        .any(|(a, b)| a != b && (a.is_finite() || b.is_finite()))
            });
        let mut age = [UNREACHED; SAMPLES];
        let mut residue = [0.; SAMPLES];
        if let Some(previous) = old {
            // Ease the seven heat/char grades, but put out quenched fire now.
            let approach = 1. - (-self.dt * 8.).exp();
            if hot {
                scar.heat = previous.scar.heat + (scar.heat - previous.scar.heat) * approach;
            }
            scar.char = previous.scar.char + (scar.char - previous.scar.char) * approach;
            for (i, a) in age.iter_mut().enumerate() {
                if !bed[i].is_finite() {
                    continue;
                }
                residue[i] = previous.sample(i).char.min(scar.char);
                if !fresh || previous.scar.heat > 0. {
                    // A flooded strip can emerge again without rekindling.
                    *a = if !hot && !previous.bed[i].is_finite() {
                        ATTACK
                    } else if (!hot || fresh) && previous.age[i] < 0. {
                        // A flooded strip can cut a previously scheduled
                        // path. Recompute from the reached side of the break.
                        UNREACHED
                    } else {
                        (previous.age[i] + self.dt).min(ATTACK)
                    };
                }
            }
        } else if !hot {
            // On arrival in a room, a cold scar is already established.
            for (a, h) in age.iter_mut().zip(bed) {
                if h.is_finite() {
                    *a = ATTACK;
                }
            }
        }
        if fresh {
            self.fresh.push(key);
        }
        self.current.insert(
            key,
            Patch {
                bed,
                source,
                wind,
                scar,
                residue,
                age,
                fresh,
                emission: None,
            },
        );
    }

    /// True for a rich observation that can still affect the next frame
    /// even after its sparse authority entry is removed.
    pub fn has_release_history(&self, key: Key) -> bool {
        self.prior
            .get(&key)
            .and_then(|p| p.emission.as_ref())
            .is_some_and(|p| p.live())
    }

    pub fn observe_release(&mut self, key: Key, authority: Authority<'_>) {
        let old = self.prior.remove(&key).filter(|p| p.emission.is_some());
        let wind = old.as_ref().map_or(authority.wind, |p| {
            let approach = 1. - (-self.dt / 0.32).exp();
            std::array::from_fn(|i| p.wind[i] + (authority.wind[i] - p.wind[i]) * approach)
        });
        let bed = authority.bed;
        let next = Emission::update(
            self.seed.unwrap_or_default(),
            key,
            self.dt,
            old.as_ref().and_then(|p| p.emission.as_deref()),
            authority,
        );
        let emission = if let Some(mut memory) = old.and_then(|p| p.emission) {
            *memory = next;
            memory
        } else {
            Box::new(next)
        };
        self.current.insert(
            key,
            Patch {
                bed,
                source: 0,
                wind,
                scar: Scar::default(),
                fresh: false,
                age: [UNREACHED; SAMPLES],
                residue: [0.; SAMPLES],
                emission: Some(emission),
            },
        );
    }

    /// Match the actual facing samples of established fires before seeding
    /// islands. A packet can include multiple rows and rooms in any order.
    pub fn finish(&mut self) {
        for &key in &self.fresh {
            let p = &self.current[&key];
            for (i, &h) in p.bed.iter().enumerate().filter(|(_, h)| h.is_finite()) {
                if p.age[i] >= 0. {
                    self.queue.push(Reverse((0, key, i)));
                }
                for d in DIRECTIONS {
                    let (k, j) = neighbor(key, i, d);
                    if k == key {
                        continue;
                    }
                    let Some(peer) = self.current.get(&k) else {
                        continue;
                    };
                    if peer.fresh
                        || peer.emission.is_some()
                        || peer.scar.heat == 0.
                        || !peer.age[j].is_finite()
                        || !connected(h, peer.bed[j])
                    {
                        continue;
                    }
                    let wait = (-(peer.age[j] * 1000.)).max(0.) as u32;
                    self.queue.push(Reverse((wait + 22, key, i)));
                }
            }
        }
        self.spread();
        // For a separate lightning strike or windblown ember, start at the
        // hottest site. A signed coordinate breaks ties independently of the
        // iteration order of resident rooms.
        self.fresh.sort_unstable_by(|a, b| {
            self.current[b]
                .scar
                .heat
                .total_cmp(&self.current[a].scar.heat)
                .then(a.cmp(b))
        });
        for n in 0..self.fresh.len() {
            let key = self.fresh[n];
            let patch = &self.current[&key];
            if patch.age.iter().all(|a| !a.is_finite()) {
                self.queue.push(Reverse((0, key, patch.source)));
                self.spread();
            }
        }
    }

    fn spread(&mut self) {
        while let Some(Reverse((ms, key, i))) = self.queue.pop() {
            let p = self.current.get_mut(&key).expect("resident fuel");
            let age = self.dt - ms as f32 * 0.001;
            if p.age[i] >= age && ms != 0 {
                continue;
            }
            p.age[i] = p.age[i].max(age);
            let p = &self.current[&key];
            for d in DIRECTIONS {
                let (k, j) = neighbor(key, i, d);
                let Some(dest) = self.current.get(&k) else {
                    continue;
                };
                if !dest.fresh || !connected(p.bed[i], dest.bed[j]) {
                    continue;
                }
                let next = ms + p.delay_ms(i, d);
                if dest.age[j] < self.dt - next as f32 * 0.001 {
                    self.queue.push(Reverse((next, k, j)));
                }
            }
        }
    }

    pub fn patch(&self, key: Key) -> Option<&Patch> {
        self.current.get(&key)
    }
}

#[cfg(test)]
mod tests;
