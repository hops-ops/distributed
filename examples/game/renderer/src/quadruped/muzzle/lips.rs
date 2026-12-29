//! Part the lips along the same curve as the painted crease. Each cut
//! edge has two skin weights and a wet folded lining between them. With
//! the jaw closed the rims coincide and the fold stays inside the head.
use super::*;
use glam::Vec3;
use std::collections::BTreeMap;

fn distance([_, y, z]: Point) -> f32 {
    y - (0.663 + 0.008 * ease(0.043, 0., z.abs()) + 0.0017 * (z * 131.).cos())
}

fn opening([x, _, z]: Point) -> f32 {
    0.94 * ease(0.582, 0.637, x) * ease(0.061, 0.002, z.abs())
}

// Distribute jaw movement from the hinge through the whole cheek.
// Concentrating the bend right at the lip stretches the skin at its corner.
fn chin(x: f32, y: f32) -> f32 {
    ease(0.471, 0.566, x) * ((0.705 - y) / 0.096).clamp(0., 1.)
}

pub(super) fn weight(p: Point) -> f32 {
    let chin = chin(p[0], p[1]);
    let lower = f32::from(distance(p) < 0.);
    chin + (lower - chin) * opening(p)
}

impl Animal {
    fn lip_edge(&mut self, upper: u32, lower: u32) -> [u32; 2] {
        let mix_at = |values: &[f32]| {
            let value = |i: u32| Vec3::from_slice(&values[3 * i as usize..]);
            (value(upper), value(lower))
        };
        let (a, b) = mix_at(&self.positions);
        let d = distance(a.into());
        let t = d / (d - distance(b.into()));
        let p = a.lerp(b, t);
        let (a, b) = mix_at(&self.colors);
        let ink = a.lerp(b, t).to_array();
        let u = self.uv[2 * upper as usize]
            + t * (self.uv[2 * lower as usize] - self.uv[2 * upper as usize]);
        let common = chin(p.x, p.y);
        let split = opening(p.into());
        let weights = [common * (1. - split), common * (1. - split) + split];
        let mut point = |w| {
            let i = self.positions.len() / 3;
            self.positions.extend(p.to_array());
            self.colors.extend(ink);
            self.uv.extend([u, w]);
            i as u32
        };
        let upper = point(weights[0]);
        if split == 0. {
            [upper; 2]
        } else {
            [upper, point(weights[1])]
        }
    }

    fn lining(&mut self, [top, bottom]: [u32; 2]) -> [u32; 4] {
        let p = Vec3::from_slice(&self.positions[3 * top as usize..]);
        let [roof, floor] = [top, bottom].map(|i| self.uv[2 * i as usize + 1]);
        let inside = Vec3::new(0.573 - p.x, 0., -p.z).normalize_or_zero();
        [
            (0., 0., 0., 0x3c1b1b),
            (0.023, 0.002, 0.43, 0x13080a),
            (0.009, -0.0006, 0.86, 0x5a2324),
            (0., 0., 1., 0x452124),
        ]
        .map(|(depth, y, q, colour)| {
            let i = self.positions.len() / 3;
            let point = p + inside * depth + Vec3::Y * y;
            self.positions.extend(point.to_array());
            self.colors.extend(rgb(colour));
            self.uv
                .extend([f32::from(TONGUE) + p.z * 4., roof + q * (floor - roof)]);
            i as u32
        })
    }

    pub(super) fn part_lips(&mut self, start: usize) {
        // One vertex lies on the opposite side to its two neighbours.
        // Keep its triangle and split the remaining trapezoid in two.
        let mut edges = BTreeMap::new();
        let mut mouth = BTreeMap::new();
        let end = self.indices.len();
        for i in (start..end).step_by(3) {
            let face = [self.indices[i], self.indices[i + 1], self.indices[i + 2]];
            let side = face.map(|v| distance(self.positions.as_chunks::<3>().0[v as usize]) < 0.);
            let Some(lone) =
                (0..3).find(|&k| side[k] != side[(k + 1) % 3] && side[k] != side[(k + 2) % 3])
            else {
                continue;
            };
            let below = side[lone];
            let [a, b, c] = [lone, (lone + 1) % 3, (lone + 2) % 3].map(|k| face[k]);
            let [l, r] = [b, c].map(|v| {
                let (upper, lower) = if below { (v, a) } else { (a, v) };
                *edges
                    .entry((upper, lower))
                    .or_insert_with(|| self.lip_edge(upper, lower))
            });
            let near = usize::from(below);
            let far = 1 - near;
            self.indices[i..i + 3].copy_from_slice(&[a, l[near], r[near]]);
            self.indices.extend([l[far], b, c, l[far], c, r[far]]);
            // Continue the cut to avoid a T-junction in the skin. Only
            // faces that can actually open need a separate lining.
            if l[0] == l[1] && r[0] == r[1] {
                continue;
            }
            let oriented = if below { [r, l] } else { [l, r] };
            let [l, r] =
                oriented.map(|edge| *mouth.entry(edge).or_insert_with(|| self.lining(edge)));
            for j in 0..l.len() - 1 {
                let [a, b, c, d] = [l[j], l[j + 1], r[j + 1], r[j]];
                self.indices.extend([a, b, c, a, c, d]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{vec2, Vec2};

    #[test]
    fn the_moving_rim_is_sewn_to_both_lips() {
        let breed = Breed(GOAT);
        let hinge = Vec2::from(breed.head_bind()[1]) + vec2(0.071, -0.061);
        for detail in [false, true] {
            let mut head = Animal::empty(breed, detail);
            head.head();
            let coords = head.uv.as_chunks::<2>().0;
            let points = head.positions.as_chunks::<3>().0;
            let mut gap = 0.0_f32;
            let mut corners = [false; 2];
            let lining = coords
                .iter()
                .enumerate()
                .filter(|(_, c)| c[0].round() == f32::from(TONGUE))
                .map(|(k, c)| (points[k], c[1]))
                .collect::<Vec<_>>();
            for (i, &[part, weight]) in coords.iter().enumerate() {
                if part.round() != f32::from(HEAD) {
                    continue;
                }
                let p = Vec3::from(points[i]);
                let j = i + 1;
                if j == points.len()
                    || points[i] != points[j]
                    || coords[j][0].round() != f32::from(HEAD)
                    || coords[j][1] - weight < 0.001
                {
                    continue;
                }
                // Identical jaw weights on both sides of each material
                // boundary keep the lining attached at every angle.
                for w in [weight, coords[j][1]] {
                    assert!(lining
                        .iter()
                        .any(|(point, side)| *point == points[i] && (w - side).abs() < 1e-6));
                }
                let jaw = |w| Vec2::from_angle(-0.106 * w).rotate(p.truncate() - hinge);
                gap = gap.max(jaw(weight).distance(jaw(coords[j][1])));
                if p.z.abs() > 0.04 {
                    corners[usize::from(p.z > 0.)] = true;
                }
            }
            assert!((0.014..0.02).contains(&gap));
            assert_eq!(corners, [true, true]);
        }
    }
}
