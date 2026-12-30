//! Close each half of the engine bay around a rounded rectangular inlet.
//! Positions and normals on the aft edge come directly from the fuselage.
use super::*;

pub(in crate::aviation) fn build(m: &mut Surface, side: f64, mut rim: Vec<(V, V)>) {
    // Continue up the centreline, behind the spinner. Both halves share
    // these positions and normals, even below the propeller shaft.
    for [x, y, n] in [
        [2.364, 0.938, -0.82],
        [2.382, 0.966, -0.43],
        [2.394, 1.003, -0.25],
        [2.401, 1.055, -0.15],
        [2.408, 1.12, -0.08],
        [2.413, 1.17, -0.067],
        [2.417, 1.232, -0.03],
        [2.418, 1.292, 0.],
        [2.418, 1.356, 0.],
        [2.414, 1.416, 0.09],
        [2.407, 1.47, 0.21],
        [2.391, 1.501, 0.63],
        [2.369, 1.518, 1.55],
    ] {
        rim.push((v(x, y, 0.), v(1., n, 0.).normalize()));
    }
    let inlet = v(2.401, 1.288, side * 0.319);
    let rings: Vec<_> = rim
        .iter()
        .map(|&(p, n)| {
            let r = v(0., p.y - inlet.y, p.z - inlet.z);
            let t = (r.y / 0.093).powi(4) + (r.z / 0.109).powi(4);
            let radius = r / t.sqrt().sqrt();
            // Sweep back the outboard end. Roll the lip over smoothly,
            // then return into a narrowing, dark plenum.
            let center = inlet - V::X * (side * radius.z * 0.21);
            let lip = center + radius * 1.12;
            let halfway = p.lerp(lip, 0.49);
            let bend = halfway - n * n.dot(halfway - p) * 0.68;
            [
                p,
                bend,
                lip,
                center + radius * 1.027 + V::X * 0.005,
                center + radius * 0.968 + V::X * 0.002,
                center + radius * 0.915 - V::X * 0.009,
                center + radius * 0.89 - V::X * 0.045,
                inlet + radius * 0.82 - V::X * 0.145,
            ]
        })
        .collect();
    let count = rings.len();
    // A material id is a vertex attribute. Repeat the lip and throat
    // vertices at finish changes so a triangle never spans two ids.
    for (first, last, paint) in [(0, 4, ENAMEL), (4, 6, DARK), (6, 7, SEAL)] {
        let start = m.points.len() as u32 / 3;
        let width = (last - first + 1) as u32;
        for (i, ring) in rings.iter().enumerate() {
            let prev = &rings[(i + count - 1) % count];
            let next = &rings[(i + 1) % count];
            for k in first..=last {
                let p = ring[k];
                let tangent = ring[(k + 1).min(ring.len() - 1)] - ring[k.saturating_sub(1)];
                let n = if k == 0 {
                    rim[i].1
                } else {
                    (next[k] - prev[k]).cross(tangent) * side
                };
                let a = m.point(p, n, paint, [p.x as f32, p.y as f32]);
                if k > first {
                    let b = start + ((i + 1) % count) as u32 * width + (k - first) as u32;
                    m.join([a - 1, b - 1, b, a], side < 0.);
                }
            }
        }
    }
    m.block(inlet - V::X * 0.15, v(0.012, 0.17, 0.192), GRILLE);
    // Offset the baffles so the backing screen is visible through them.
    for y in [-0.053, -0.019, 0.016, 0.051] {
        m.oriented(
            inlet + v(-0.081, y, 0.),
            [v(0.035, 0.008, 0.), V::Y * 0.004, V::Z * 0.207],
            DARK,
        );
    }
    m.block(inlet - V::X * 0.063, v(0.013, 0.186, 0.007), ALLOY);
    exhaust(m, side);
}

/// Form a smooth elbow rather than capping each length of the exhaust.
/// Distance along the pipe also drives the heat discolouration in WGSL.
fn exhaust(m: &mut Surface, side: f64) {
    let a = v(1.62, 1.004, side * 0.33);
    let b = v(1.562, 0.689, side * 0.386);
    let c = v(1.391, 0.67, side * 0.449);
    let axis = (c - b).normalize();
    let lateral = (a - b).cross(c - b).normalize();
    const STEPS: u32 = 16;
    let mut prev = a;
    let mut travel = 0.;
    for i in 0..=10 {
        let t = f64::from(i) * 0.1;
        let p = a.lerp(b, t).lerp(b.lerp(c, t), t);
        let tangent = (b - a).lerp(c - b, t).normalize();
        travel += (p - prev).length();
        prev = p;
        for j in 0..STEPS {
            let angle = TAU * f64::from(j) / f64::from(STEPS);
            let n = lateral * angle.cos() + tangent.cross(lateral) * angle.sin();
            let id = m.point(p + n * 0.044, n, TITANIUM, [travel as f32, 0.]);
            if i > 0 {
                let next = if j + 1 == STEPS {
                    id + 1 - STEPS
                } else {
                    id + 1
                };
                m.join([id - STEPS, next - STEPS, next, id], false);
            }
        }
    }
    m.lathe(
        c,
        axis,
        &[
            [0., 0.044],
            [0.058, 0.046],
            [0.06, 0.048],
            [0.066, 0.048],
            [0.067, 0.041],
        ],
        16,
        DARK,
    );
    m.lathe(c, axis, &[[0.067, 0.041], [-0.017, 0.036]], 16, SEAL);
    m.disc(c - axis * 0.016, axis, 0.036, 16, SEAL);
}
