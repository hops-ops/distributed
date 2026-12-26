//! A bounded optical projection of active ember transfers. Fires continue
//! to evolve on the authority even when no client observes the flights.
use super::{Woodland, ALPHABET, CELLS, GRID};

pub(super) const LOCAL_LIMIT: usize = 24;
const WIDTH: usize = 5;
const MAX_BYTES: usize = 1 + WIDTH * (LOCAL_LIMIT + 1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Firebrand {
    pub from: usize,
    target: usize,
    pub progress: f32,
    pub duration: f32,
    pub heat: f32,
    pub sampled: f64,
}

impl Firebrand {
    /// The target is either in the same fuel grid or one of four adjacent
    /// grids, at the entry cell matching the recorded seam lane.
    pub fn landing(self) -> ((i32, i32), usize) {
        if self.target < CELLS {
            return ((0, 0), self.target);
        }
        let lane = (self.target - CELLS) % GRID;
        match (self.target - CELLS) / GRID {
            0 => ((1, 0), lane * GRID),
            1 => ((-1, 0), lane * GRID + GRID - 1),
            2 => ((0, 1), lane),
            _ => ((0, -1), CELLS - GRID + lane),
        }
    }

    /// Outward transfer to a neighbouring fuel grid. This is the optical
    /// trail of a sent disturbance and never triggers another ignition.
    pub fn crossing(offset: (i32, i32), lane: usize, sent_ms: u64) -> Option<Self> {
        if lane >= GRID {
            return None;
        }
        let (edge, from) = match offset {
            (1, 0) => (0, lane * GRID + GRID - 1),
            (-1, 0) => (1, lane * GRID),
            (0, 1) => (2, CELLS - GRID + lane),
            (0, -1) => (3, lane),
            _ => return None,
        };
        Some(Self {
            from,
            target: CELLS + edge * GRID + lane,
            progress: 0.,
            duration: 1.25,
            heat: 1.,
            sampled: sent_ms as f64 * 0.001,
        })
    }

    pub fn fraction(self, now: f64) -> f32 {
        self.progress + ((now - self.sampled) as f32).max(0.) / self.duration
    }

    // Thirty bits. Seven source, eight target, seven progress, six
    // duration and two radiance. No per-particle world coordinates.
    fn append(self, output: &mut String) {
        let age = (self.progress.clamp(0., 1.) * 127.).round() as u32;
        let span = ((self.duration - 1.) * 20.).round().clamp(0., 63.) as u32;
        let heat = ((self.heat - 0.67) * 10.).round().clamp(0., 3.) as u32;
        let bits = self.from as u32
            | ((self.target as u32) << 7)
            | (age << 15)
            | (span << 22)
            | (heat << 28);
        for j in 0..WIDTH {
            output.push(ALPHABET[((bits >> (j * 6)) & 63) as usize] as char);
        }
    }

    /// The header records the sample quarter inside the replicated Unix
    /// second. Discard malformed or incomplete observations atomically.
    pub fn read(epoch: u32, payload: &str, into: &mut Vec<Self>) {
        into.clear();
        let Some((&quarter, items)) = payload.as_bytes().split_first() else {
            return;
        };
        if payload.len() > MAX_BYTES
            || !(b'0'..=b'3').contains(&quarter)
            || !items.len().is_multiple_of(WIDTH)
        {
            return;
        }
        let sampled = f64::from(epoch) + f64::from(quarter - b'0') * 0.25;
        for chunk in items.as_chunks::<WIDTH>().0 {
            let mut bits = 0u32;
            for symbol in chunk.iter().rev() {
                let Some(value) = ALPHABET.iter().position(|c| c == symbol) else {
                    into.clear();
                    return;
                };
                bits = (bits << 6) | value as u32;
            }
            let from = (bits & 127) as usize;
            let target = ((bits >> 7) & 255) as usize;
            if from >= CELLS || target >= CELLS + GRID * 4 {
                into.clear();
                return;
            }
            into.push(Self {
                from,
                target,
                sampled,
                progress: ((bits >> 15) & 127) as f32 / 127.,
                duration: 1. + ((bits >> 22) & 63) as f32 * 0.05,
                heat: 0.67 + (bits >> 28) as f32 * 0.1,
            });
        }
    }
}

impl Woodland {
    pub fn airborne(&self, sample_ms: u64, outgoing: Option<Firebrand>) -> String {
        let sampled = sample_ms as f64 * 0.001;
        let crossing = outgoing.filter(|e| sampled >= e.sampled && e.fraction(sampled) < 1.);
        let flames = &self.front.embers;
        if flames.is_empty() && crossing.is_none() {
            return String::new();
        }
        let mut result = String::with_capacity(MAX_BYTES);
        result.push((b'0' + ((sample_ms / 250) % 4) as u8) as char);
        let index = |[x, y]: [usize; 2]| y * GRID + x;
        for e in flames.iter().take(LOCAL_LIMIT) {
            Firebrand {
                from: index(e.from),
                target: index(e.to),
                progress: e.progress,
                duration: e.life / self.burn_clock,
                heat: e.heat,
                sampled,
            }
            .append(&mut result);
        }
        if let Some(mut e) = crossing {
            e.progress = e.fraction(sampled);
            e.append(&mut result);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combustion::{Ember, FuelCell};

    #[test]
    fn every_active_ember_and_one_seam_fit_an_atomic_snapshot() {
        let epoch = 1_798_016_413u32;
        let when = u64::from(epoch) * 1000 + 750;
        let mut forest = Woodland::new(8, 40., |_| FuelCell::default());
        forest.burn_clock = 0.5;
        assert!(forest.airborne(when, None).is_empty());
        forest.front.embers.resize(
            LOCAL_LIMIT,
            Ember {
                from: [8, 4],
                to: [9, 3],
                heat: 0.87,
                life: 1.42,
                progress: 0.435,
                size: 0.28,
            },
        );
        let mut seen = Vec::new();
        for (dir, from, to) in [
            ((1, 0), 69, 60),
            ((-1, 0), 60, 69),
            ((0, 1), 96, 6),
            ((0, -1), 6, 96),
        ] {
            let seam = Firebrand::crossing(dir, 6, when - 500);
            let bytes = forest.airborne(when, seam);
            assert_eq!(bytes.len(), 126);
            Firebrand::read(epoch, &bytes, &mut seen);
            assert_eq!(seen.len(), 25);
            let a = seen[0];
            let b = seen[24];
            assert_eq!(a.from, 48);
            assert_eq!(a.landing(), ((0, 0), 39));
            assert!((a.duration - 2.84).abs() < 0.025);
            assert!((a.progress - 0.435).abs() < 0.004);
            assert_eq!(a.sampled, f64::from(epoch) + 0.75);
            assert_eq!(b.from, from);
            assert_eq!(b.landing(), (dir, to));
            assert!((b.progress - 0.4).abs() < 0.004);
            assert!(b.fraction(a.sampled + 0.8) >= 1.);
            for invalid in [
                bytes + "XXXXX",
                "200000____!".into(),
                "0_____".into(),
                "2--".into(),
            ] {
                Firebrand::read(epoch, &invalid, &mut seen);
                assert!(seen.is_empty());
            }
        }
    }
}
