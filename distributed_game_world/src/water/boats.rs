//! Nine weighted waterline probes and world-space wakes for small vessels.
//! The host may sample any surveyed free surface including wave displacement.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VesselPose {
    pub height: f32,
    pub pitch: f32,
    pub roll: f32,
    pub submerged: f32,
}

/// Fit the hull's waterline through three cross sections. The bow and stern
/// samples resolve pitch, paired port/starboard samples resolve roll, and
/// the probe mean gives heave independent of the reference water datum.
/// The callback supplies (surface elevation, bed elevation).
pub fn vessel_pose(
    at: [f32; 2],
    heading: f32,
    half_length: f32,
    half_width: f32,
    draft: f32,
    mut probe: impl FnMut([f32; 2]) -> (f32, f32),
) -> VesselPose {
    let (s, c) = heading.sin_cos();
    let mut samples = [[0.; 3]; 3];
    let mut submerged = 0.;
    for (across, row) in samples.iter_mut().enumerate() {
        for (along, h) in row.iter_mut().enumerate() {
            let a = (along as f32 - 1.) * half_length;
            let b = (across as f32 - 1.) * half_width;
            let (surface, bed) = probe([at[0] + a * c - b * s, at[1] + a * s + b * c]);
            *h = surface.max(bed + draft * 0.22);
            submerged += ((surface - bed) / draft.max(0.03)).clamp(0., 1.) / 9.;
        }
    }
    VesselPose {
        height: samples.iter().flatten().sum::<f32>() / 9.,
        pitch: (samples.iter().map(|r| r[2] - r[0]).sum::<f32>() / (6. * half_length.max(0.01)))
            .atan()
            .clamp(-0.42, 0.42),
        roll: (samples[2]
            .iter()
            .zip(samples[0])
            .map(|(a, b)| a - b)
            .sum::<f32>()
            / (6. * half_width.max(0.01)))
        .atan()
        .clamp(-0.48, 0.48),
        submerged,
    }
}

/// Local displacement and free-surface coverage around one floating hull.
/// Heights are metres and derivatives are metres per metre in world axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HullSample {
    pub height: f32,
    pub slope: [f32; 2],
    pub foam: f32,
    /// Zero outside the hull and one under its interior. A renderer can
    /// fade or clip the water fragment with this coverage.
    pub exclusion: f32,
}

const SHOULDER_IN: f32 = 0.93;
const SHOULDER_OUT: f32 = 1.38;
const TROUGH_OUT: f32 = 2.30;
// The bump is symmetric in its interval. The radial area integral is
// therefore proportional to interval width times midpoint radius.
const TROUGH_WEIGHT: f32 = (SHOULDER_OUT - SHOULDER_IN) * (SHOULDER_OUT + SHOULDER_IN)
    / ((TROUGH_OUT - SHOULDER_OUT) * (TROUGH_OUT + SHOULDER_OUT));

/// Compact bow and shoulder disturbance with its compensating trough.
/// Coordinates match `vessel_pose` and the host supplies water-relative
/// velocity in the same horizontal axes. This field describes local
/// free-surface redistribution. The separate Kelvin wake retains history.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HullDisplacement {
    center: [f32; 2],
    forward: [f32; 2],
    radii: [f32; 2],
    amplitude: f32,
    foam: f32,
    bias: [f32; 2],
    dimensions: [f32; 2],
}

impl HullDisplacement {
    pub fn new(
        center: [f32; 2],
        heading: f32,
        half_length: f32,
        half_width: f32,
        draft: f32,
        submerged: f32,
        relative_velocity: [f32; 2],
    ) -> Self {
        if !center
            .into_iter()
            .chain(relative_velocity)
            .chain([heading, half_length, half_width, draft, submerged])
            .all(f32::is_finite)
            || half_length <= 0.
            || half_width <= 0.
            || draft <= 0.
        {
            return Self {
                center: [0.; 2],
                forward: [1., 0.],
                radii: [1.; 2],
                amplitude: 0.,
                foam: 0.,
                bias: [0.; 2],
                dimensions: [1.; 2],
            };
        }
        let (s, c) = heading.sin_cos();
        let velocity = relative_velocity.map(|v| v.clamp(-12., 12.));
        let along = velocity[0] * c + velocity[1] * s;
        let across = -velocity[0] * s + velocity[1] * c;
        let speed = along.hypot(across);
        let wet = submerged.clamp(0., 1.);
        // Head rises with the square of the Froude number and saturates
        // at the small craft's practical draft. A stationary hull has
        // a subtle meniscus and a symmetrical compensating depression.
        let froude2 = speed * speed / (9.81 * (2. * half_length).max(0.2));
        let amplitude = (draft * (0.045 + 0.72 * froude2 / (0.60 + froude2)) * wet).min(0.145);
        Self {
            center,
            forward: [c, s],
            radii: [
                (half_length * 0.98).max(0.04),
                (half_width * 0.80).max(0.04),
            ],
            amplitude,
            foam: ((speed - 0.45) / 3.8).clamp(0., 1.) * wet,
            bias: [along, across].map(|v| 0.72 * v / (speed + 0.65)),
            dimensions: [half_length, half_width],
        }
    }

    /// Three naturally aligned GPU vectors, in order.
    /// Center and heading, elliptical radii and amplitudes, velocity
    /// direction bias and nominal hull dimensions.
    pub fn packed(self) -> [[f32; 4]; 3] {
        [
            [
                self.center[0],
                self.center[1],
                self.forward[0],
                self.forward[1],
            ],
            [self.radii[0], self.radii[1], self.amplitude, self.foam],
            [
                self.bias[0],
                self.bias[1],
                self.dimensions[0],
                self.dimensions[1],
            ],
        ]
    }

    pub fn sample(self, point: [f32; 2]) -> HullSample {
        if self.amplitude <= 0. || !point.into_iter().all(f32::is_finite) {
            return HullSample::default();
        }
        let [c, s] = self.forward;
        let delta = [point[0] - self.center[0], point[1] - self.center[1]];
        let local = [delta[0] * c + delta[1] * s, -delta[0] * s + delta[1] * c];
        let u = local[0] / self.radii[0];
        let v = local[1] / self.radii[1];
        let r2 = u * u + v * v;
        if !r2.is_finite() || r2 >= TROUGH_OUT * TROUGH_OUT {
            return HullSample::default();
        }
        // Approximate the clinker hull's waterplane. Its stern is wider
        // and the raised, pointed bow narrows. The edge feather is small
        // enough to keep the open interior dry while avoiding hard seams.
        let t = local[0] / self.dimensions[0];
        let a = t.abs().min(1.);
        let sheer = 0.13 * a.powi(3) + 0.09 * t.clamp(0., 1.).powi(4);
        let spread = (1. - a * a).max(0.).sqrt() * (1. - 0.25 * t.clamp(-1., 1.))
            + 0.06 * (1. - t.clamp(-1., 1.));
        let beam = self.dimensions[1] * spread * (0.72 - 2.2 * sheer).max(0.18);
        let margin = (0.025 * self.dimensions[1] / 0.58).min(0.035);
        let edge = (self.dimensions[0] * (1. - t.abs())).min(beam + margin - local[1].abs());
        let feather = (edge / 0.045).clamp(0., 1.);
        let exclusion = feather * feather * (3. - 2. * feather);
        let r = r2.sqrt();
        if r <= SHOULDER_IN {
            return HullSample {
                exclusion,
                ..HullSample::default()
            };
        }
        let shoulder = r < SHOULDER_OUT;
        let (low, high, weight) = if shoulder {
            (SHOULDER_IN, SHOULDER_OUT, 1.)
        } else {
            (SHOULDER_OUT, TROUGH_OUT, -TROUGH_WEIGHT)
        };
        let k = ((r - low) / (high - low)).clamp(0., 1.);
        // Quartic compact bump, with zero height and first derivative
        // at each end. Compensating annular integrals cancel exactly.
        let profile = 16. * k * k * (1. - k) * (1. - k) * weight;
        let radial = 32. * k * (1. - k) * (1. - 2. * k) * weight / (high - low);
        let direction = [u / r, v / r];
        let lead = self.bias[0] * direction[0] + self.bias[1] * direction[1];
        let angular = 1. + lead;
        // Gradient of the radial bump plus the angular compression.
        let gradient: [f32; 2] = std::array::from_fn(|i| {
            let turn = (self.bias[i] - lead * direction[i]) / r;
            self.amplitude * (radial * angular * direction[i] + profile * turn) / self.radii[i]
        });
        HullSample {
            height: self.amplitude * profile * angular,
            slope: [
                gradient[0] * c - gradient[1] * s,
                gradient[0] * s + gradient[1] * c,
            ],
            foam: if shoulder {
                self.foam * profile * (0.55 + 0.45 * lead)
            } else {
                0.
            },
            exclusion,
        }
    }
}

/// An emitted wake ring, independent of the vessel's subsequent heading.
/// The WateryJS (MIT) lateral spread and exponential decay are adapted to
/// the small craft's speed range. All positions are signed world metres.
#[derive(Clone, Copy, Debug)]
pub struct Wake {
    pub position: [f64; 2],
    pub heading: f32,
    pub born: f64,
    pub speed: f32,
    pub level: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WakeRing {
    pub radius: f32,
    pub wavelength: f32,
    pub amplitude: f32,
    pub foam: f32,
}
impl Wake {
    pub fn sample(self, seconds: f64) -> Option<WakeRing> {
        let age = (seconds - self.born) as f32;
        if !(0.0..6.).contains(&age) || self.speed < 0.45 {
            return None;
        }
        let speed = self.speed.min(12.);
        Some(WakeRing {
            radius: 0.45 + 0.30 * speed * age,
            wavelength: (0.085 * speed * speed).clamp(0.42, 1.8) * (1. + 0.06 * age),
            amplitude: 0.032 * speed.sqrt() * (-age / 3.1).exp(),
            foam: (speed / 4.).clamp(0., 1.) * (-age / 2.5).exp(),
        })
    }
}

/// Drift the centre of an expanding wake with the water parcel it was
/// emitted into. Expensive current queries use a fixed simulation interval.
/// A render frame only evaluates the short remainder, so the path does
/// not depend on frame rate, camera movement or the vessel's current pose.
#[derive(Clone, Copy, Debug)]
pub struct DriftingWake {
    origin: Wake,
    flow: [f32; 2],
    step: i8,
}

impl DriftingWake {
    const STEP: f64 = 0.125;

    pub fn new(origin: Wake) -> Self {
        Self {
            origin,
            flow: [0.; 2],
            step: -1,
        }
    }

    fn at(&self, dt: f64) -> [f64; 2] {
        std::array::from_fn(|i| self.origin.position[i] + f64::from(self.flow[i]) * dt)
    }

    /// Return the world-space centre. No contact means the wake grounded,
    /// froze or left the resident terrain and can be released.
    pub fn advance(
        &mut self,
        now: f64,
        mut current: impl FnMut([f64; 2]) -> Option<(f32, [f32; 2])>,
    ) -> Option<Wake> {
        self.origin.sample(now)?;
        let age = now - self.origin.born;
        let step = (age / Self::STEP).floor() as i8;
        if !age.is_finite() || step < self.step {
            return None;
        }
        while self.step < step {
            self.origin.position = self.at(Self::STEP);
            let (level, velocity) = current(self.origin.position)?;
            self.origin.level = level;
            self.flow = velocity;
            self.step += 1;
        }
        Some(Wake {
            position: self.at(age - f64::from(self.step) * Self::STEP),
            ..self.origin
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hull_tracks_signed_surface_grade_and_keeps_ground_contact_finite() {
        let p = vessel_pose([-14., 25.], 0., 0.8, 0.4, 0.18, |p| {
            (1. + p[0] * 0.12 + p[1] * 0.08, -2.)
        });
        assert!((p.height - 1.32).abs() < 1e-5);
        assert!((p.pitch - 0.12_f32.atan()).abs() < 1e-5);
        assert!((p.roll - 0.08_f32.atan()).abs() < 1e-5);
        assert_eq!(p.submerged, 1.);
        let dry = vessel_pose([0., 0.], 0., 0.8, 0.4, 0.18, |_| (-1., 0.));
        assert!(dry.height > 0.);
        assert_eq!(dry.submerged, 0.);
    }
    fn contact(center: [f32; 2], heading: f32, velocity: [f32; 2]) -> HullDisplacement {
        HullDisplacement::new(center, heading, 1.28, 0.58, 0.23, 1., velocity)
    }

    #[test]
    fn hull_contact_shifts_the_crest_into_water_relative_motion() {
        let center = [-15., 6.];
        let stationary = contact(center, 0., [0.; 2]);
        let bow = [center[0] + 1.155 * 0.98 * 1.28, center[1]];
        let stern = [2. * center[0] - bow[0], center[1]];
        let port = [center[0], center[1] + 1.155 * 0.8 * 0.58];
        let starboard = [center[0], 2. * center[1] - port[1]];
        let rest_bow = stationary.sample(bow);
        let rest_stern = stationary.sample(stern);
        assert!((rest_bow.height - rest_stern.height).abs() < 1e-6);
        assert!(rest_bow.height > 0.);
        assert_eq!(rest_bow.foam, 0.);

        for (velocity, leading, following) in [
            ([3.8, 0.], bow, stern),
            ([-3.8, 0.], stern, bow),
            ([0., 3.8], port, starboard),
            ([0., -3.8], starboard, port),
        ] {
            let hull = contact(center, 0., velocity);
            let front = hull.sample(leading);
            let back = hull.sample(following);
            assert!(front.height > back.height * 2.);
            assert!(front.height > rest_bow.height);
            assert!(front.foam > back.foam && back.foam > 0.);
            assert_eq!(hull.sample(center).exclusion, 1.);
            assert_eq!(front.exclusion, 0.);
        }
    }

    #[test]
    fn hull_contact_rotates_the_surface_and_analytic_gradient() {
        let point = [0.7, 0.49];
        let hull = contact([0.; 2], 0., [2., -1.]);
        let sample = hull.sample(point);
        let rotated =
            contact([0.; 2], std::f32::consts::FRAC_PI_2, [1., 2.]).sample([-point[1], point[0]]);
        assert!((sample.height - rotated.height).abs() < 1e-6);
        assert!((sample.foam - rotated.foam).abs() < 1e-6);
        assert!((sample.slope[0] - rotated.slope[1]).abs() < 1e-5);
        assert!((sample.slope[1] + rotated.slope[0]).abs() < 1e-5);
        for point in [point, [1.65, 0.42]] {
            let sample = hull.sample(point);
            for axis in 0..2 {
                let mut before = point;
                let mut after = point;
                before[axis] -= 0.0005;
                after[axis] += 0.0005;
                let difference = (hull.sample(after).height - hull.sample(before).height) / 0.001;
                assert!((difference - sample.slope[axis]).abs() < 0.002);
            }
        }
    }

    #[test]
    fn hull_contact_redistributes_water_locally_at_bounded_amplitude() {
        let step = 0.025;
        for velocity in [[0.; 2], [4., 0.], [-2., 3.], [0., 12.]] {
            let hull = contact([0.; 2], 0.3, velocity);
            let mut positive = 0_f64;
            let mut negative = 0_f64;
            for x in -128..128 {
                for y in -80..80 {
                    let point = [(x as f32 + 0.5) * step, (y as f32 + 0.5) * step];
                    let sample = hull.sample(point);
                    assert!((0. ..=1.).contains(&sample.foam));
                    assert!((0. ..=1.).contains(&sample.exclusion));
                    assert!(sample.height.is_finite() && sample.height.abs() <= 0.25);
                    assert!(sample.slope.iter().all(|v| v.is_finite() && v.abs() < 3.5));
                    let volume = f64::from(sample.height * step * step);
                    positive += volume.max(0.);
                    negative += volume.min(0.);
                }
            }
            assert!(positive > 0. && positive < 0.23 * 1.28 * 0.58 * 4.);
            assert!((positive + negative).abs() < positive * 0.001);
            assert_eq!(hull.sample([4., 4.]), HullSample::default());
        }
    }

    #[test]
    fn hull_contact_waterline_and_pack_include_dry_and_invalid_inputs() {
        let hull = contact([0.; 2], 0., [0.; 2]);
        // The real craft has an asymmetric planform. Its raised forward
        // section exposes water at a point still inside the wide stern.
        assert!(hull.sample([-0.76, 0.29]).exclusion > 0.95);
        assert_eq!(hull.sample([0.76, 0.29]).exclusion, 0.);
        assert_eq!(hull.sample([0., 0.58]).exclusion, 0.);
        assert_eq!(hull.sample([0., 0.]).exclusion, 1.);
        assert_eq!(hull.sample([f32::NAN, 0.]), HullSample::default());
        let packed = hull.packed();
        assert_eq!(packed[0], [0., 0., 1., 0.]);
        assert_eq!(packed[1], [1.28 * 0.98, 0.58 * 0.8, 0.23 * 0.045, 0.]);
        assert_eq!(packed[2], [0., 0., 1.28, 0.58]);
        for (draft, submerged) in [(0.23, 0.), (0., 1.), (f32::NAN, 1.)] {
            let dry = HullDisplacement::new([0.; 2], 0., 1.28, 0.58, draft, submerged, [2., 0.]);
            assert_eq!(dry.packed()[1][2], 0.);
            assert_eq!(dry.sample([0.; 2]), HullSample::default());
        }
    }

    #[test]
    fn wakes_spread_and_decay_independently_of_current() {
        let w = Wake {
            position: [-12., 49.],
            heading: 0.5,
            born: 8.,
            speed: 4.,
            level: -0.5,
        };
        let early = w.sample(8.).unwrap();
        let later = w.sample(10.).unwrap();
        assert!(
            later.radius > early.radius
                && later.foam < early.foam
                && later.amplitude < early.amplitude
        );
        assert!(w.sample(15.).is_none());
    }

    #[test]
    fn wake_advects_across_a_signed_cut_and_expires_at_the_bank() {
        let wake = Wake {
            position: [-20.5, 48.],
            heading: 0.85,
            born: 100.,
            speed: 5.,
            level: -0.47,
        };
        let mut coarse = DriftingWake::new(wake);
        let mut fine = coarse;
        let current = |[x, _]: [f64; 2]| {
            (x < -17.).then_some(if x < -20. {
                (-0.47, [1., 0.])
            } else {
                (-0.46, [2., -1.])
            })
        };
        for frame in 0..120 {
            fine.advance(100. + f64::from(frame) / 120., current)
                .unwrap();
        }
        let a = coarse.advance(101., current).unwrap();
        let b = fine.advance(101., current).unwrap();
        assert_eq!(a.position, [-19., 47.5]);
        assert_eq!(a.level, -0.46);
        assert_eq!(a.sample(101.), wake.sample(101.));
        assert_eq!(a.position, b.position);
        assert!(coarse.advance(103., current).is_none());
        assert!(fine.advance(106., |_| unreachable!()).is_none());
    }
}
