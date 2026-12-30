//! Follow the actual curved windscreen rather than rotating a rigid rod
//! through the cockpit. One table of contact points serves both panes.
//! The blade, its sprung arm and the dry arc use the same sweep in WGSL.
use super::*;

const ROWS: u32 = 25;
const STEPS: u32 = 32;

fn contact(i: u32, stroke: u32) -> (V, V) {
    let r = 0.78 * f64::from(i) / f64::from(ROWS - 1);
    let (sin, cos) = (0.495 - 1.135 * f64::from(stroke) / f64::from(STEPS)).sin_cos();
    let at = |x, t| fuselage::skin_point(Kind::Helicopter, x, t);
    let x = 2.43 - r * cos / 1.47;
    let t = 0.92 + r * sin / 0.56;
    let side = at(x, t + 0.001) - at(x, t - 0.001);
    let axis = at(x + 0.001, t) - at(x - 0.001, t);
    let n = side.cross(axis).normalize();
    (at(x, t) + n * 0.009, n)
}

/// Store displacements so rest positions also work in the depth pass.
pub fn travel() -> Vec<[f32; 4]> {
    let mut table = Vec::with_capacity((ROWS * (STEPS + 1)) as usize);
    for stroke in 0..=STEPS {
        for i in 0..ROWS {
            let d = contact(i, stroke).0 - contact(i, 0).0;
            table.push([d.x as f32, d.y as f32, d.z as f32, 0.]);
        }
    }
    table
}

pub(super) fn build(m: &mut Surface, side: f64) {
    let point = |i, offset: f64| {
        let (p, n) = contact(i, 0);
        (p + n * offset) * v(1., 1., side)
    };
    let pivot = point(0, 0.);
    m.oval(pivot, v(0.047, 0.049, 0.05), 14, INK);
    m.cylinder(point(0, 0.034), point(0, 0.053), 0.023, 8, DARK);
    for (start, end, height, r, finish) in [
        (0, 14, 0.031, 0.011, DARK),
        (12, 15, 0.018, 0.017, SEAL),
        (5, 24, 0., 0.009, SEAL),
        (5, 24, 0.009, 0.006, DARK),
    ] {
        for i in start..end {
            let first = m.uv.len();
            m.pipe(point(i, height), point(i + 1, height), r, finish);
            // A pipe has two rings. Each endpoint follows its own track
            // on the compound curve. Zero is reserved for fixed hardware.
            let rings = &mut m.uv[first..];
            let stride = rings.len() / 2;
            for (row, ring) in rings.chunks_exact_mut(stride).enumerate() {
                for pair in ring.as_chunks_mut::<2>().0 {
                    pair[1] = (1 + i + row as u32) as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sweep_table_tracks_the_glass_without_crossing_the_centre_seal() {
        let path = travel();
        assert_eq!(path.len(), 25 * 33);
        for k in 0..=STEPS {
            for i in 0..ROWS {
                let (p, n) = contact(i, k);
                assert!(n.x > 0. && p.z > 0.04 && p.z < 0.83, "{p:?}");
                let [x, y, z, _] = path[(k * ROWS + i) as usize];
                let at = contact(i, 0).0 + v(x.into(), y.into(), z.into());
                assert!((p - at).length() < 1e-6);
            }
        }
    }
}
