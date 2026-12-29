//! Body cross-sections run up the keel from the rump to the throat.
//! The skin, coverts and wisps follow the same curve even at the collar.
use super::{ease, linear, scatter, Plumage, Point, BODY, CONTOUR, HACKLE, PI, TAU};
use glam::Vec3;

// Forward distance, centre, vertical radius and half-width in metres.
const KEEL: [[f32; 4]; 12] = [
    [-0.307, 0.026, 0.002, 0.003],
    [-0.269, 0.029, 0.034, 0.049],
    [-0.203, 0.024, 0.068, 0.074],
    [-0.128, 0.019, 0.097, 0.093],
    [-0.059, 0.008, 0.113, 0.103],
    [0.013, 0.005, 0.126, 0.112],
    [0.073, 0.006, 0.137, 0.116],
    [0.119, 0.018, 0.136, 0.107],
    [0.165, 0.036, 0.123, 0.094],
    [0.202, 0.056, 0.098, 0.079],
    [0.234, 0.073, 0.071, 0.055],
    [0.247, 0.097, 0.018, 0.019],
];

fn surface(t: f32, az: f32, loft: f32, owl: bool) -> Point {
    let last = KEEL.len() - 1;
    let pos = t.clamp(0., 1.) * last as f32;
    let i = (pos as usize).min(last - 1);
    let r = pos - i as f32;
    let [x, y, h, w] = std::array::from_fn(|k| {
        let a = KEEL[i][k];
        let b = KEEL[i + 1][k];
        let m = (b - KEEL[i.saturating_sub(1)][k]) * 0.5;
        let n = (KEEL[(i + 2).min(last)][k] - a) * 0.5;
        a + r * (m + r * (3. * (b - a) - 2. * m - n + r * (m + n + 2. * (a - b))))
    });
    let (side, up) = az.sin_cos();
    let ruff = if owl { 0.011 * ease(0.12, 0.62, t) } else { 0. };
    let radius = ruff + loft;
    [x, y + (h + radius) * up, (w + radius) * side]
}

struct Palette {
    back: Vec3,
    chest: Vec3,
    ink: Vec3,
    owl: bool,
}

impl Palette {
    fn color(&self, x: f32, az: f32, seed: f32, shaft: f32) -> Vec3 {
        let (side, up) = az.sin_cos();
        let neck = ease(0.69, 0.9, x);
        let flank = ease(0.49, 0.94, side.abs());
        let saddle = ease(-0.28, 0.38, up + 0.21 * neck - 0.13 * seed);
        let back = self
            .back
            .lerp(self.ink, (0.45 * seed + 0.21 * shaft).min(1.));
        let pale = self.chest * (0.79 + 0.21 * seed);
        let underside = if self.owl {
            // The transverse bars vanish under the facial disc and throat.
            let bar = ease(0.71, 0.22, (x * 45. + 2.9 * up + 0.57 * seed).sin().abs());
            let pigment = bar * (0.19 + 0.79 * flank) * ease(0.82, 0.56, x);
            pale.lerp(self.ink, pigment)
        } else {
            // Long chestnut dashes on the breast, concentrated in the
            // darker band at the waist. The throat and vent stay light.
            let belt = ease(0.21, 0.055, (x - 0.49 - 0.041 * flank).abs());
            let stripe = ease(
                0.17,
                0.91,
                (az * 17. + 1.03 * (5. * az + 16. * x).sin() + x * 6. + 1.51 * seed).sin(),
            );
            let streak = (0.39 * stripe + 0.67 * shaft) * ease(0.41, 0.963, seed + 0.33 * belt);
            let warmth = 0.084 + 0.18 * flank + 0.43 * neck;
            let breast = pale.lerp(self.back, warmth);
            let stain = (0.77 + 0.29 * belt + streak * 0.13) * streak + 0.198 * belt;
            breast.lerp(self.ink, stain.min(0.92))
        };
        underside.lerp(back, saddle)
    }
}

const STRAP: u8 = 29;

/// Set the pin on the slope of the keel, just clear of the coverts.
/// Keep the same seating with the lower resolution body.
pub(super) fn clasp(m: &mut Plumage, owl: bool) {
    let fit = |dt: f32| Vec3::from(surface(0.753 + dt, PI, 0.011, owl));
    let tangent = fit(0.001) - fit(-0.001);
    let mut setting = crate::charm::Setting {
        positions: &mut m.positions,
        colors: &mut m.colors,
        uv: &mut m.uv,
        indices: &mut m.indices,
    };
    setting.place(fit(0.), tangent.cross(Vec3::Z), 0.034);
    // A split leather loop passes under the setting, then disappears
    // beneath the scapular feathers short of the moving wing joint.
    let hide = Vec3::from(linear(if owl { 0x364957 } else { 0x673921 }));
    for side in [-1., 1.] {
        let band = |t: f32, u: f32, piping: f32| {
            let (across, thick) = (u * TAU).sin_cos();
            let arch = (1.2 * PI * t).sin();
            let x = 0.752 + 0.061 * arch - 0.154 * t * t + (0.018 + 0.0025 * piping) * across;
            let az = PI + side * (0.092 + 1.726 * t);
            let lift = 0.0106 + (0.0033 + 0.0019 * piping) * thick - 0.028 * ease(0.68, 1., t);
            let leather = hide * (0.64 + 0.46 * thick);
            (surface(x, az, lift, owl), leather.into())
        };
        m.grid(STRAP, [22, 8], [10, 5], |t, u| band(t, u, 0.));
        if !m.distant {
            // A rolled brass keeper. The distant mesh uses the strip
            // of brass on the leather itself, in the same place.
            let start = m.uv.len();
            m.patch(STRAP, 6, 12, |t, u| {
                let roll = ease(0., 0.32, t.min(1. - t));
                band(0.167 + 0.038 * t, u, 1.12 * roll - 0.12)
            });
            for pair in m.uv[start..].as_chunks_mut::<2>().0 {
                pair[1] += 2.;
            }
        }
    }
}

pub(super) fn build(m: &mut Plumage, owl: bool) {
    let palette = if owl {
        Palette {
            back: linear(0xf4f2e8).into(),
            chest: linear(0xfaf9f6).into(),
            ink: linear(0x665444).into(),
            owl,
        }
    } else {
        Palette {
            back: linear(0x80503a).into(),
            chest: linear(0xffedcc).into(),
            ink: linear(0x382320).into(),
            owl,
        }
    };
    let distant = m.distant;
    m.grid(BODY, [33, 34], [23, 32], |t, u| {
        let az = TAU * u;
        (
            surface(t, az, if distant { 0.007 } else { 0. }, owl),
            if distant {
                palette
                    .color(t, az, 0.57 + 0.27 * (t * 93. + az * 13.).sin(), 0.36)
                    .into()
            } else {
                (palette.color(t, az, 0.47, 0.21) * 0.84).into()
            },
        )
    });

    if distant {
        return;
    }
    // Stagger wide coverts up the breast. Along the collar the shafts
    // spread to either side instead of crossing the centre of the bib.
    let mut random = scatter(732);
    for row in 0..15 {
        for col in 0..24 {
            let origin = 0.14 + (row as f32 + random() * 0.43) * 0.058;
            let az = TAU * (col as f32 + 0.5 * (row % 2) as f32 + 0.37 * random()) / 24.;
            let seed = random();
            let span = (0.115 + 0.073 * random()).min(origin);
            let width = 0.15 + 0.04 * random();
            let lift = 0.004 + 0.004 * random();
            let fan = az.sin() * ease(0.39, 0.96, origin) * 0.15 + (random() - 0.5) * 0.069;
            m.patch(CONTOUR, 3, 2, |t, u| {
                let cross = 2. * u - 1.;
                let tip = (1. - 0.59 * t * t * t) * cross;
                let x = origin - span * t * (1. - 0.142 * cross * cross * ease(0.52, 0.99, t));
                let angle = az + width * tip + fan * t;
                let p = surface(x, angle, 0.001 + lift * t - 0.002 * tip * tip, owl);
                let c = palette.color(x, angle, seed, 1. - cross.abs());
                (p, (c * (0.74 + 0.31 * t - 0.08 * tip * tip)).into())
            });
        }
    }
    // Sparse, much shorter soft edges break the large contour shapes.
    for i in 0..1670 {
        let az = TAU * (i as f32 * 0.618034 + 0.008 * random()).fract();
        let origin = 0.125 + 0.835 * ((i as f32 + random()) / 1670.);
        let seed = random();
        let span = 0.05 + 0.053 * random();
        let lift = 0.0065 + 0.005 * random();
        let width = 0.038 + 0.056 * random();
        let flick = 0.079 * az.sin() * ease(0.41, 0.86, origin) + 0.123 * (random() - 0.5);
        let tail = 0.073 * (random() - 0.5);
        let dark = palette.color(origin, az, seed, 0.59);
        let light = palette.color(origin - span, az + flick, seed, 0.32);
        m.patch(HACKLE, 2, 1, |t, u| {
            let x = origin - span * t;
            let twist = flick * t + tail * t * t;
            let angle = az + width * (2. * u - 1.) * (1. - 0.936 * t * t) + twist;
            let p = surface(
                x,
                angle,
                -0.0004 + lift * (0.73 * t + (t * PI * 0.69).sin() * 0.37),
                owl,
            );
            (p, (dark.lerp(light, t) * (0.87 + 0.22 * t)).into())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leather_is_seated_between_the_underside_and_face_of_the_clasp() {
        for (owl, distant) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut m = Plumage {
                distant,
                ..Default::default()
            };
            clasp(&mut m, owl);
            let points = m
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(m.uv.as_chunks::<2>().0);
            let mut centres = points
                .clone()
                .filter(|(_, uv)| **uv == [26., 0.5])
                .map(|(p, _)| Vec3::from(*p));
            let back = centres.next().unwrap();
            let face = centres.next().unwrap();
            let axis = (face - back).normalize();
            let mut joined = [false; 2];
            for (&p, &[u, t]) in points {
                if u.round() != f32::from(STRAP) || t > 0.11 {
                    continue;
                }
                let d = face - Vec3::from(p);
                if d.reject_from_normalized(axis).length() < 0.028 {
                    assert!(d.dot(axis) > 0.003 && d.dot(axis) < face.distance(back));
                    joined[usize::from(p[2] > 0.)] = true;
                }
            }
            assert_eq!(joined, [true; 2]);
        }
    }
}
