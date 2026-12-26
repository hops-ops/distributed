//! Small world-anchored ground survey for the vortex skirt and flying debris.
use game_sim::mobpit::ROOM_SIZE;

pub(crate) const SIDE: usize = 5;
pub(crate) const CELLS: usize = SIDE * SIDE;
pub(crate) const PACKED: usize = CELLS.div_ceil(2);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Contact {
    pub height: f32,
    pub water: f32,
}

impl Contact {
    pub fn surface(bed: f32, level: f32, frozen: bool) -> Self {
        let depth = (level - bed).max(0.);
        let wet = (depth / 0.30).clamp(0., 1.);
        Self {
            height: bed.max(level + if frozen && depth > 0.035 { 0.018 } else { 0. }),
            water: wet * wet * (3. - 2. * wet) * if frozen { 0.55 } else { 1. },
        }
    }
    fn mix(self, b: Self, t: f32) -> Self {
        Self {
            height: self.height + (b.height - self.height) * t,
            water: self.water + (b.water - self.water) * t,
        }
    }
}

/// Absolute renderer XZ to the canonical game room and its local XY.
pub(crate) fn owner([x, z]: [f64; 2]) -> ((i32, i32), [f32; 2]) {
    let span = f64::from(ROOM_SIZE);
    let point = [x, -z];
    let [rx, ry] = point.map(|n| ((n + span * 0.5) / span).floor() as i32);
    (
        (rx, ry),
        [
            (point[0] - f64::from(rx) * span) as f32,
            (point[1] - f64::from(ry) * span) as f32,
        ],
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ContactGrid {
    center: [f64; 2],
    pub spacing: f32,
    cells: [Contact; CELLS],
}

impl ContactGrid {
    pub fn survey(
        center: [f64; 2],
        radius: f64,
        mut sample: impl FnMut([f64; 2]) -> Contact,
    ) -> Self {
        let spacing = (2.2 * radius) as f32;
        let cells = std::array::from_fn(|i| {
            let p = [(i % SIDE) as f64 - 2., (i / SIDE) as f64 - 2.];
            sample(std::array::from_fn(|axis| {
                center[axis] + p[axis] * f64::from(spacing)
            }))
        });
        Self {
            center,
            spacing,
            cells,
        }
    }
    pub fn core(self) -> Contact {
        self.cells[CELLS / 2]
    }
    pub fn settle(&mut self, core: Contact) {
        let shift = core.height - self.core().height;
        for p in &mut self.cells {
            p.height += shift;
        }
        self.cells[CELLS / 2].water = core.water;
    }
    pub fn at(&self, p: [f64; 2]) -> Contact {
        let [u, v] = std::array::from_fn(|i| {
            ((p[i] - self.center[i]) / f64::from(self.spacing) + 2.).clamp(0., 4.) as f32
        });
        let [x, y] = [u, v].map(|n| (n.floor() as usize).min(SIDE - 2));
        let a = self.cells[y * SIDE + x].mix(self.cells[y * SIDE + x + 1], u - x as f32);
        let b =
            self.cells[(y + 1) * SIDE + x].mix(self.cells[(y + 1) * SIDE + x + 1], u - x as f32);
        a.mix(b, v - y as f32)
    }
    pub fn packed(&self) -> ([f32; 4], [[f32; 4]; PACKED]) {
        let core = self.core();
        let mut meta = [self.spacing, 0., 0., core.water];
        let mut data = [[0.; 4]; PACKED];
        for (i, c) in self.cells.iter().enumerate() {
            let h = c.height - core.height;
            meta[1] = meta[1].min(h);
            meta[2] = meta[2].max(h);
            data[i / 2][i % 2 * 2] = h;
            data[i / 2][i % 2 * 2 + 1] = c.water;
        }
        (meta, data)
    }
}

#[derive(Default)]
pub(crate) struct ContactHistory(Option<(u32, [f64; 2], f64, Contact)>);
impl ContactHistory {
    pub fn sample(&mut self, id: u32, center: [f64; 2], time: f64, next: Contact) -> Contact {
        let value = self
            .0
            .filter(|(old, p, at, _)| {
                *old == id && (p[0] - center[0]).hypot(p[1] - center[1]) < 20. && time >= *at
            })
            .map_or(next, |(_, _, at, prior)| {
                prior.mix(next, (1. - (-(time - at).min(0.5) / 0.18).exp()) as f32)
            });
        self.0 = Some((id, center, time, value));
        value
    }
    pub fn clear(&mut self) {
        self.0 = None;
    }
}

/// Stable floating-point phases for the native column and GPU volume.
pub(crate) fn motion(seed: u32, time: f64, phase: f64) -> ([f32; 4], f32, f32) {
    let tau = std::f64::consts::TAU;
    let cycle = time / 4.6;
    let pick = |n: f64, salt: u32| {
        f64::from(distributed_game_world::variation(seed ^ (n.floor() as i64 as u32) ^ salt) >> 8)
            / 16_777_216.
            * 32.
    };
    (
        [
            (0.37 * time + phase).rem_euclid(tau) as f32,
            (-0.29 * time + 1.7 * phase + 1.2).rem_euclid(tau) as f32,
            pick(cycle, 0x5cf1_2477) as f32,
            pick(cycle + 0.5, 0x9a1e_83cb) as f32,
        ],
        cycle.rem_euclid(1.) as f32,
        (time * 0.002).rem_euclid(1.) as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn survey_anchors_height_and_water_at_signed_room_cuts() {
        assert_eq!(owner([-20.01, 20.01]), ((-1, -1), [19.99, 19.99]));
        assert_eq!(owner([-20., 20.]), ((0, 0), [-20., -20.]));
        assert_eq!(
            owner([40_000_000.25, -40_000_019.75]),
            ((1_000_000, 1_000_000), [0.25, 19.75])
        );
        assert_eq!(
            Contact::surface(1.2, -0.4, false),
            Contact {
                height: 1.2,
                water: 0.
            }
        );
        assert_eq!(
            Contact::surface(-3., -0.4, false),
            Contact {
                height: -0.4,
                water: 1.
            }
        );
        let ice = Contact::surface(-2., -0.4, true);
        assert!((ice.height + 0.382).abs() < 1e-6 && ice.water < 1.);
        let p = [-40_000_000., 40_000_000.];
        let mut field = ContactGrid::survey(p, 10., |[x, _]| Contact {
            height: ((x - p[0]) * 0.01) as f32,
            water: 0.5,
        });
        assert!((field.at([p[0] + 11., p[1]]).height - 0.11).abs() < 1e-6);
        field.settle(Contact {
            height: 0.7,
            water: 0.5,
        });
        assert!((field.at([p[0] + 11., p[1]]).height - 0.81).abs() < 1e-6);
        let (meta, data) = field.packed();
        assert!(meta[1] < 0. && meta[2] > 0. && data[CELLS / 4][(CELLS / 2) % 2 * 2].abs() < 1e-6);
    }
    #[test]
    fn contact_settles_without_jumps_and_new_fronts_get_new_phases() {
        let mut history = ContactHistory::default();
        let dry = Contact {
            height: 1.,
            water: 0.,
        };
        let wet = Contact {
            height: -0.4,
            water: 1.,
        };
        assert_eq!(history.sample(5, [0., 0.], 100., dry), dry);
        let a = history.sample(5, [0.5, 0.], 100.02, wet);
        assert!(a.height < dry.height && a.height > wet.height);
        assert_eq!(history.sample(6, [0.5, 0.], 100.02, wet), wet);
        history.clear();
        assert_eq!(history.sample(6, [0.5, 0.], 100.03, dry), dry);
        let epoch = 1_798_011_000.;
        let (a, frac_a, wide_a) = motion(5, epoch, 0.2);
        let (b, frac_b, wide_b) = motion(5, epoch + 0.01, 0.2);
        assert!(((b[0] - a[0]).rem_euclid(std::f32::consts::TAU) - 0.0037).abs() < 1e-5);
        assert_ne!(frac_a, frac_b);
        assert_ne!(wide_a, wide_b);
        assert_ne!(motion(5, epoch, 0.2).0, motion(6, epoch, 0.2).0);
    }
}
