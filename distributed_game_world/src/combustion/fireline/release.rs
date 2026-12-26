//! Interpolate negotiated observations at the existing metre roots. The
//! release envelope never propagates or allocates fuel to a new root.
use super::{Key, SAMPLES, SIDE};
use crate::ecology::woodland::{FirePatch, FireSample};

const NEGLIGIBLE: f32 = 0.00012;
const STALE_AFTER: f32 = 0.65;

pub struct Authority<'a> {
    pub tick: u64,
    /// Seconds between the latest authority observation and display time.
    pub elapsed: f32,
    pub patch: Option<&'a FirePatch>,
    /// Dry draw elevations. Nonfinite entries immediately stop local output.
    pub bed: [f32; SAMPLES],
    /// Persistent soil support, including inundated sites.
    pub ground: u16,
    /// Coarse persistent residue is used if no detailed sample is available.
    pub char: f32,
    pub wind: [f32; 2],
}

pub(super) struct Emission {
    tick: u64,
    generation: Option<u16>,
    blocked: u16,
    variation: [f32; SAMPLES],
    pub sites: [FireSample; SAMPLES],
    pub quench: Option<(usize, f32)>,
}

impl Emission {
    pub fn live(&self) -> bool {
        self.sites
            .iter()
            .any(|s| s.release > 0. || s.glow > 0. || s.smoke > 0. || s.heat > 0.)
    }

    pub fn update(
        seed: u32,
        key: Key,
        dt: f32,
        old: Option<&Self>,
        observation: Authority<'_>,
    ) -> Self {
        let Authority {
            tick,
            elapsed,
            patch,
            bed,
            ground,
            char,
            ..
        } = observation;
        let elapsed = elapsed.max(0.);
        let same_tick = old.is_some_and(|p| p.tick >= tick);
        let generation = patch
            .map(|p| p.generation)
            .or(old.and_then(|p| p.generation));
        let reached = patch.map_or(0, |p| p.reached);
        let quenched = patch.map_or(0, |p| p.quenched);
        let blocked = bed.iter().enumerate().fold(quenched, |mask, (i, height)| {
            mask | (u16::from(!height.is_finite()) << i)
        }) | old.filter(|_| same_tick).map_or(0, |p| p.blocked);

        let variation = old.map_or_else(
            || std::array::from_fn(|i| tuft(seed, key, i)),
            |p| p.variation,
        );
        let mut demand = 0.;
        let mut weighted = 0.;
        let gas: [f32; SAMPLES] = std::array::from_fn(|i| {
            if (reached & !blocked) & (1 << i) == 0 || elapsed > STALE_AFTER {
                return 0.;
            }
            let target = patch.map_or(0., |p| p.sites[i].release);
            let weight = 0.65 + 0.7 * variation[i];
            demand += target;
            weighted += target * weight;
            target * weight
        });
        // Shape the tuft field within the reported release budget. A warm
        // or fully spent site has no gas to redistribute.
        let normalization = if weighted > 0. { demand / weighted } else { 0. };

        let mut quench = None;
        let sites = std::array::from_fn(|i| {
            let bit = 1 << i;
            let before = old.map_or_else(FireSample::default, |p| p.sites[i]);
            let target = patch.map_or_else(FireSample::default, |p| p.sites[i]);
            let residue = if ground & bit == 0 {
                0.
            } else if patch.is_some() {
                if old.is_some() {
                    approach(before.char, target.char, dt, 0.22)
                } else {
                    target.char
                }
            } else if old.is_some() && char > 0. {
                // During retirement retain the detailed footprint. A later
                // coarse correction or complete recovery can reduce it.
                before.char.min(char + 1. / 7.)
            } else {
                char
            };
            if blocked & bit != 0 {
                // One wisp from the hottest point actually hit by water.
                // No impulse on a cold baseline, a missing row or an
                // invalid support sample. Next frame this point is cold.
                if quenched & bit != 0 {
                    let hot = before.release.max(before.glow * 0.7);
                    if hot > quench.map_or(0.05, |(_, power)| power) {
                        quench = Some((i, hot));
                    }
                }
                return FireSample {
                    char: residue,
                    ..FireSample::default()
                };
            }

            let burning = reached & bit != 0;
            let age = if burning {
                target.age + elapsed
            } else {
                before.age + dt
            };
            let wood = if burning { target.wood } else { before.wood };
            // If the owner advanced a coarse generation for a fresh local
            // source, older, still-burning roots retain their own onset.
            let established = old.is_some_and(|p| {
                !burning || p.generation == generation || (age - before.age).abs() < 0.6
            });
            let age = if established && burning {
                age.max(before.age + dt)
            } else {
                age
            };
            let supplied = burning && elapsed <= STALE_AFTER;
            let pattern = variation[i];
            let rise = 0.10 + 0.15 * pattern;
            let attack = if burning { smooth(age / rise) } else { 1. };
            let release = gas[i] * normalization * attack;
            let glow = if supplied {
                target.glow * (0.35 + 1.06 * pattern)
            } else {
                0.
            };
            let smoke = if supplied { target.smoke * attack } else { 0. };
            let heat = if supplied { target.heat } else { 0. };
            if !established {
                // A late watcher sees the reported current age. It does
                // not replay the beginning of a settled flame.
                return FireSample {
                    release,
                    glow,
                    smoke,
                    heat,
                    age,
                    char: residue,
                    wood,
                };
            }

            let gas_tail = if wood {
                0.26 + 0.31 * pattern
            } else {
                0.12 + 0.30 * pattern
            };
            let glow_tail = if wood {
                1.5 + 1.8 * pattern
            } else {
                0.60 + 1.90 * pattern
            };
            let gas_time = if release > before.release {
                0.04 + 0.05 * pattern
            } else {
                gas_tail
            };
            FireSample {
                release: approach(before.release, release, dt, gas_time),
                glow: approach(
                    before.glow,
                    glow,
                    dt,
                    if glow > before.glow { 0.14 } else { glow_tail },
                ),
                // Only observed smolder can emit new airborne density.
                // Existing smoke is transported by the renderer.
                smoke,
                heat,
                age,
                char: residue,
                wood,
            }
        });
        Self {
            tick: old.map_or(tick, |p| p.tick.max(tick)),
            generation,
            blocked,
            quench,
            variation,
            sites,
        }
    }
}

fn approach(previous: f32, target: f32, dt: f32, seconds: f32) -> f32 {
    if previous == target {
        return target;
    }
    let value = target + (previous - target) * (-dt / seconds).exp();
    if value < NEGLIGIBLE {
        0.
    } else {
        value
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Smooth world-space variation, sampled across cell and room boundaries.
/// A smaller grain varies individual sprouts inside the broad tussocks.
fn tuft(seed: u32, key: Key, i: usize) -> f32 {
    let [x, y] = [
        key[0] * SIDE as i64 + (i % SIDE) as i64,
        key[1] * SIDE as i64 + (i / SIDE) as i64,
    ];
    const SCALE: i64 = 5;
    let value = |x: i64, y: i64| {
        let salt = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        crate::fraction(seed ^ salt)
    };
    let [u, v] = [x.div_euclid(SCALE), y.div_euclid(SCALE)];
    let [a, b] = [x, y].map(|p| smooth(p.rem_euclid(SCALE) as f32 / SCALE as f32));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let broad = lerp(
        lerp(value(u, v), value(u + 1, v), a),
        lerp(value(u, v + 1), value(u + 1, v + 1), a),
        b,
    );
    0.74 * broad + 0.26 * value(x + 713, y - 371)
}
