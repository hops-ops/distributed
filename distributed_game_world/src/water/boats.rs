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
    #[test]
    fn wakes_spread_and_decay_at_the_original_emission_site() {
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
}
