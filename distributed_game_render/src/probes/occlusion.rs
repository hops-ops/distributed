//! Visibility to dynamic emitters. Each light affects less than seven metres.
//! Cache only the reachable lattice sites, indexed by absolute coordinates.
use super::{location, Bounds, Statistics, DIMENSIONS, SPACING};
use crate::visibility::Hierarchy;
use std::collections::HashMap;

pub(super) const REACH: f32 = 7.;
const WIDTH: [usize; 3] = [5, 7, 5];
const WORDS: usize = (WIDTH[0] * WIDTH[1] * WIDTH[2]).div_ceil(64);
const _: () = {
    // A strict sphere of influence cannot contain two probes with the
    // same remainder on any axis where their coordinates differ.
    let mut i = 0;
    while i < 3 {
        assert!(WIDTH[i] as f64 * SPACING[i] >= 2. * REACH as f64);
        i += 1;
    }
};

#[derive(Default)]
struct Mask {
    known: [u64; WORDS],
    blocked: [u64; WORDS],
}

type Lights = HashMap<[u64; 3], Mask>;

#[derive(Default)]
pub(super) struct Occluders {
    region: Option<Bounds>,
    tree: Hierarchy,
    current: Lights,
    previous: Lights,
}

impl Occluders {
    pub fn invalidate(&mut self, min: [f64; 3], max: [f64; 3]) -> bool {
        if self
            .region
            .is_some_and(|b| (0..3).all(|i| b.max[i] >= min[i] && b.min[i] <= max[i]))
        {
            *self = Self::default();
            return true;
        }
        false
    }

    pub fn prepare(
        &mut self,
        first: [f64; 3],
        lit: bool,
        survey: Option<impl FnOnce(Bounds) -> Vec<Bounds>>,
    ) {
        let Some(survey) = survey else {
            if self.region.is_some() {
                *self = Self::default();
            }
            return;
        };
        std::mem::swap(&mut self.current, &mut self.previous);
        self.current.clear();
        if !lit {
            return;
        }
        let min = first.map(|v| v - f64::from(REACH));
        let max: [f64; 3] = std::array::from_fn(|i| {
            first[i] + SPACING[i] * (DIMENSIONS[i] - 1) as f64 + f64::from(REACH)
        });
        if self
            .region
            .is_some_and(|b| (0..3).all(|i| min[i] >= b.min[i] && max[i] <= b.max[i]))
        {
            return;
        }
        // A margin lets the camera move two cells without a second survey.
        let region = Bounds {
            min: std::array::from_fn(|i| min[i] - 2. * SPACING[i]),
            max: std::array::from_fn(|i| max[i] + 2. * SPACING[i]),
        };
        self.tree = Hierarchy::new(survey(region));
        self.region = Some(region);
        self.previous.clear();
    }

    // Key by the actual position. A moving lamp gets a clean mask while
    // flicker, source order and camera motion all reuse the same segments.
    pub fn segments(&mut self, point: [f64; 3]) -> Option<Segments<'_>> {
        self.tree.bounds()?;
        let key = point.map(f64::to_bits);
        let mask = self
            .current
            .entry(key)
            .or_insert_with(|| self.previous.remove(&key).unwrap_or_default());
        Some(Segments {
            tree: &self.tree,
            mask,
            point,
        })
    }
}

pub(super) struct Segments<'a> {
    tree: &'a Hierarchy,
    mask: &'a mut Mask,
    point: [f64; 3],
}

impl Segments<'_> {
    pub fn blocked(&mut self, key: [i64; 3], stats: &mut Statistics) -> bool {
        let [x, y, z] = std::array::from_fn(|i| key[i].rem_euclid(WIDTH[i] as i64) as usize);
        let n = x + WIDTH[0] * (y + WIDTH[1] * z);
        let word = n / 64;
        let bit = 1u64 << (n % 64);
        if self.mask.known[word] & bit == 0 {
            stats.traced += 1;
            self.mask.known[word] |= bit;
            let end = location(key);
            let origin = self.point;
            let inverse: [f64; 3] = std::array::from_fn(|i| (end[i] - origin[i]).recip());
            if self.tree.intersects(|bounds| {
                // Open interval. A lamp on a facade must illuminate the
                // street, while the wall blocks paths going into the shop.
                let (mut enter, mut exit) = (0.0001_f64, 0.9999_f64);
                for i in 0..3 {
                    if inverse[i].is_infinite() {
                        if origin[i] < bounds.min[i] || origin[i] > bounds.max[i] {
                            return false;
                        }
                    } else {
                        let a = (bounds.min[i] - origin[i]) * inverse[i];
                        let b = (bounds.max[i] - origin[i]) * inverse[i];
                        enter = enter.max(a.min(b));
                        exit = exit.min(a.max(b));
                        if enter >= exit {
                            return false;
                        }
                    }
                }
                true
            }) {
                self.mask.blocked[word] |= bit;
            }
        }
        if self.mask.blocked[word] & bit == 0 {
            return false;
        }
        stats.blocked += 1;
        true
    }
}
