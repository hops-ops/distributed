//! Terrain-aware third-person boom for the normally horizontal diver.
//! A shore can obstruct the preferred azimuth; a nearby clear side angle
//! usually preserves the whole swimmer without retreating into their mesh.

const CLEARANCE: f64 = 0.25;
const SAMPLE: f64 = 0.25;

fn norm(p: [f64; 3]) -> f64 {
    p[0].hypot(p[1]).hypot(p[2])
}

fn clear_length(
    target: [f64; 3],
    offset: [f64; 3],
    submerged: bool,
    probe: &mut impl FnMut([f64; 2]) -> Option<(f64, f64)>,
) -> f64 {
    let distance = norm(offset);
    let steps = (distance / SAMPLE).ceil().max(1.) as usize;
    for step in 1..=steps {
        let t = step as f64 / steps as f64;
        let p: [f64; 3] = std::array::from_fn(|i| target[i] + offset[i] * t);
        let Some((bed, level)) = probe([p[0], p[2]]) else {
            return (step - 1) as f64 / steps as f64;
        };
        if p[1] < bed + CLEARANCE || (submerged && p[1] > level - 0.12) {
            return (step - 1) as f64 / steps as f64;
        }
    }
    1.
}

fn offset(yaw: f64, pitch: f64, distance: f64) -> [f64; 3] {
    let (s, c) = yaw.sin_cos();
    let (up, flat) = pitch.sin_cos();
    [flat * s * distance, up * distance, flat * c * distance]
}

pub(crate) fn boom(
    target: [f64; 3],
    desired: [f64; 3],
    previous: Option<[f64; 3]>,
    dt: f64,
    keep_submerged: bool,
    mut probe: impl FnMut([f64; 2]) -> Option<(f64, f64)>,
) -> [f64; 3] {
    let distance = norm(desired);
    let yaw = desired[0].atan2(desired[2]);
    let pitch = desired[1].atan2(desired[0].hypot(desired[2]));
    let submerged = keep_submerged
        && probe([target[0], target[2]]).is_some_and(|(_, level)| target[1] < level - 0.18);
    let fraction = clear_length(target, desired, submerged, &mut probe);
    let mut best = desired.map(|v| v * fraction);
    let mut score = norm(best);
    if fraction < 0.97 {
        // Favor retaining the requested orbit. When obstructed, a clear
        // side view outranks a cropped, nearly zero-length boom.
        for angle in [
            0.,
            0.43,
            -0.43,
            0.86,
            -0.86,
            1.38,
            -1.38,
            2.1,
            -2.1,
            std::f64::consts::PI,
        ] {
            for elevation in [pitch, (pitch + 0.18).min(0.48), pitch * 0.6, 0.035] {
                let candidate = offset(yaw + angle, elevation, distance);
                let clearance = clear_length(target, candidate, submerged, &mut probe);
                let length = distance * clearance;
                let merit = length - angle.abs() * 0.28 - (elevation - pitch).abs() * 0.48;
                if merit > score {
                    best = candidate.map(|v| v * clearance);
                    score = merit;
                }
            }
        }
    }
    if norm(best) < 2.65 {
        // In a narrow cut a view from above the water is preferable to
        // intersecting the diver. These elevated candidates can leave the
        // water column, but must still clear the visible bed.
        for elevation in [0.65, 0.95, 1.24, 1.43] {
            for angle in [0., 0.85, -0.85, 1.7, -1.7] {
                let candidate = offset(yaw + angle, elevation, distance.max(3.5));
                let clearance = clear_length(target, candidate, false, &mut probe);
                let length = norm(candidate) * clearance;
                let merit = length - 0.30 * angle.abs() - 0.5;
                if merit > score {
                    best = candidate.map(|v| v * clearance);
                    score = merit;
                }
            }
        }
    }

    if let Some(previous) = previous {
        let blend = 1. - (-dt.clamp(0., 100.) / 100.).exp();
        let eased = std::array::from_fn(|i| previous[i] + (best[i] - previous[i]) * blend);
        // Smooth orbit recovery only through a clear segment. Never move
        // the camera through a bank merely to interpolate two safe poses.
        let still_submerged = submerged
            && probe([target[0] + best[0], target[2] + best[2]])
                .is_some_and(|(_, level)| target[1] + best[1] < level - 0.12);
        if norm(eased) >= 2.45 && clear_length(target, eased, still_submerged, &mut probe) >= 0.999
        {
            return eased;
        }
    }
    // The only short-boom fallback is a genuinely enclosed pocket.
    if norm(best) < 0.1 {
        [0., 0.25, 0.07]
    } else {
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clear_water_preserves_the_requested_boom() {
        let preferred = [0., 0.6, 4.];
        assert_eq!(
            boom([0., 0.8, 0.], preferred, None, 16., true, |_| Some((
                0., 2.
            ))),
            preferred,
        );
    }

    #[test]
    fn a_bank_behind_the_swimmer_selects_a_clear_side_view() {
        let pond = |p: [f64; 2]| {
            let bed = if p[1] > 0.8 && p[0].abs() < 1.2 {
                1.6
            } else {
                0.
            };
            Some((bed, 2.4))
        };
        let pose = boom([0., 0.8, 0.], [0., 0.5, 4.2], None, 16., true, pond);
        assert!(norm(pose) > 3.5 && pose[0].abs() > 1.2, "{pose:?}");
        assert_eq!(clear_length([0., 0.8, 0.], pose, true, &mut { pond }), 1.);
    }
}
