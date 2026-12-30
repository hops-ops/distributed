//! Short-field approach guides. All housings are part of the airport
//! mesh. The lenses are one transparent batch on all ten approaches.
use super::*;
use game_sim::mobpit::airfield::islands::{west, EAST, EAST_HEIGHT, NORTH, NORTH_HEIGHT, STRIP};

/// The card's corner passes in the normal attribute and the lens colour
/// in the same material as its solid housing. The vertex shader expands
/// it towards the eye in the aircraft's local space.
pub(super) fn halo(glass: &mut Surface, center: V, lens: Paint) {
    let paint = Paint(lens.0, lens.1 + 28.);
    let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
    let ids = corners.map(|[x, y]| glass.point(center, v(x, y, 0.), paint, [x as f32, y as f32]));
    glass.join(ids, false);
}

pub(super) fn approaches(m: &mut Surface) -> Surface {
    let mut lights = Surface::default();
    for (bounds, height) in [
        (STRIP, 0.),
        (EAST, EAST_HEIGHT),
        (NORTH, NORTH_HEIGHT),
        (west::COPPERCROSS, west::DECK),
        (west::BREAKWATER, west::BREAKWATER_DECK),
    ] {
        let [l, b, r, t] = bounds.map(f64::from);
        let center = v((l + r) * 0.5, height.into(), -(b + t) * 0.5);
        let long = (r - l).max(t - b) * 0.5;
        let width = (r - l).min(t - b) * 0.5;
        let axis = if r - l > t - b { V::X } else { -V::Z };
        let count = (long * 2. / 18.).round() as i32;
        for side in [-1., 1.] {
            let start = center - axis * long + V::Y.cross(axis) * side * (width + 0.28);
            for i in 0..=count {
                let station = start + axis * (2. * long * f64::from(i) / f64::from(count));
                scenery::lamp(m, &mut lights, station, WHITE);
            }
        }
        for dir in [axis, -axis] {
            let threshold = center - dir * long;
            let left = V::Y.cross(dir);
            let lens = |m: &mut Surface, at: V, tag: f32| {
                let a = left * 2.;
                let b = V::Y * 2.;
                m.panel(
                    [at + a - b, at - a - b, at - a + b, at + a + b],
                    Paint(0xffffff, tag),
                );
            };
            for i in 0..4 {
                let station = threshold + dir * 136. + left * (width + 3.3 + 2.65 * i as f64);
                let at = station + V::Y * 0.46;
                let case = |m: &mut Surface, offset: V, x: f64, y: f64, z: f64, paint: Paint| {
                    m.oriented(at + offset, [dir * x, V::Y * y, left * z], paint);
                };
                for side in [-1., 1.] {
                    let foot = station + left * (side * 0.32);
                    m.pipe(foot, foot + V::Y * 0.42, 0.046, ALLOY);
                }
                case(m, V::ZERO, 0.5, 0.31, 0.95, PAINT);
                case(m, -dir * 0.181, 0.21, 0.289, 0.93, STRIPE);
                case(m, -dir * 0.284, 0.022, 0.212, 0.851, SEAL);
                for bulb in [-1., 0., 1.] {
                    m.disc(
                        at - dir * 0.297 + left * (bulb * 0.258),
                        -dir,
                        0.072,
                        10,
                        ALLOY,
                    );
                }
                lens(&mut lights, at - dir * 0.307, i as f32);
            }
            // Inset, flush with the pavement. A green threshold seen on
            // approach becomes a red stop bar from the reciprocal end.
            for i in -4..=4 {
                let base = threshold + dir * 0.91 + left * (i as f64 * width * 0.218);
                m.cylinder(base, base + V::Y * 0.019, 0.128, 10, DARK);
                m.oval(base + V::Y * 0.02, v(0.082, 0.032, 0.082), 8, ALLOY);
                lens(&mut lights, base + V::Y * 0.058, 4.);
            }
        }
    }
    lights
}
