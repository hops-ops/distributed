//! Crystals as they grow: a six-sided column that closes to a point.
use super::*;

/// One crystal. No two of its faces are the same distance from its axis, or it
/// would look like turned on a lathe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shard {
    pub foot: Point,
    /// Of length 1.
    pub axis: Point,
    /// From the axis to the sides.
    pub wide: f32,
    /// From the foot to the point.
    pub tall: f32,
    /// From blue-green at 0 to violet at 1.
    pub hue: f32,
}

impl Shard {
    /// The way out of each face, and how far from the foot it is: six sides, six
    /// slopes, and the end in the ground. `render/shard.wgsl` knows the first twelve
    /// from the same numbers.
    fn planes(&self) -> [(Point, f32); 13] {
        let Self { foot, axis, .. } = *self;
        let side = unit(cross(axis, [0.31, 0.17, 0.93]));
        let third = cross(axis, side);
        let phase = foot[0] * 7.1 + foot[1] * 3.7 + foot[2] * 5.3;
        std::array::from_fn(|k| {
            let (s, c) = ((k % 6) as f32 * TAU / 6.).sin_cos();
            let out = add(scaled(side, c), scaled(third, s));
            let uneven = (phase + 2.4 * k as f32).sin();
            match k {
                0..6 => (out, self.wide * (1. + 0.18 * uneven)),
                6..12 => (
                    add(scaled(out, 0.788), scaled(axis, 0.616)),
                    // Three slopes meet in the point, the others only cut its corners.
                    0.616 * self.tall + self.wide * if k % 2 == 1 { 0.26 } else { 0.05 * uneven },
                ),
                _ => (scaled(axis, -1.), 0.3 * self.tall),
            }
        })
    }

    /// The corners of each face, counterclockwise as seen from outside.
    pub fn faces(&self) -> Vec<Vec<Point>> {
        let planes = self.planes();
        let dot = |a: Point, b: Point| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let cut = |(k, &(n, far)): (usize, &(Point, f32))| {
            let u = unit(cross(n, [0.61, 0.53, 0.59]));
            let v = cross(n, u);
            let size = 2. * (self.tall + self.wide);
            let mut face: Vec<Point> = [u, v, scaled(u, -1.), scaled(v, -1.)]
                .iter()
                .map(|&way| add(scaled(n, far), scaled(way, size)))
                .collect();
            for (_, &(m, near)) in planes.iter().enumerate().filter(|&(j, _)| j != k) {
                let over = |p: Point| dot(p, m) - near;
                face = (0..face.len())
                    .flat_map(|i| {
                        let (p, q) = (face[i], face[(i + 1) % face.len()]);
                        let (a, b) = (over(p), over(q));
                        let t = a / (a - b);
                        let crossing = add(scaled(p, 1. - t), scaled(q, t));
                        [
                            (a <= 0.).then_some(p),
                            ((a <= 0.) != (b <= 0.)).then_some(crossing),
                        ]
                    })
                    .flatten()
                    .collect();
            }
            face.iter().map(|&p| add(self.foot, p)).collect()
        };
        let faces = planes.iter().enumerate().map(cut);
        faces.filter(|face: &Vec<Point>| face.len() > 2).collect()
    }
}

/// Crystals of one kind that stand as close as they can, `height` to the tallest
/// point. The host decides where a visitor may walk.
pub fn outcrop(mesh: &mut Mesh, origin: Point, height: f32, seed: u32) {
    let mut rng = Random::new(seed);
    let turn = rng.range(0., TAU);
    let kind = rng.range(0., 1.);
    let hue = 0.2 * kind + if kind < 0.5 { 0. } else { 0.8 };
    let count = 8 + (height * 9.) as usize;
    mesh.shards.extend((0..count).map(|i| {
        // The tallest stands nearly upright. Toward the edge they are small and lean out.
        let out = (i as f32 / count as f32).sqrt();
        let (s, c) = (turn + i as f32 * 2.399_963).sin_cos();
        let grown = if i == 0 { 1. } else { rng.range(0.5, 1.) };
        let tall = height * grown * (0.16 + 0.84 * (1. - out).powf(1.2));
        let (lean, up) = (0.06 + 0.75 * out + rng.range(-0.12, 0.12)).sin_cos();
        let away = height * if i == 0 { 0. } else { 0.09 + 0.19 * out };
        Shard {
            foot: add(origin, [c * away, -0.04 * height, s * away]),
            axis: [c * lean, up, s * lean],
            wide: 0.015 + tall * rng.range(0.09, 0.15),
            tall,
            hue: hue + rng.range(-0.06, 0.06),
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crystal_is_closed_and_as_large_as_it_says() {
        let mut mesh = Mesh::default();
        for seed in 0..40 {
            outcrop(&mut mesh, [3., 0.5, -7.], 0.3 + 0.1 * seed as f32, seed);
        }
        assert!(mesh.shards.len() > 500);
        for shard in &mesh.shards {
            let faces = shard.faces();
            assert!((10..=13).contains(&faces.len()), "{}", faces.len());
            let minus = |a: Point, b: Point| add(a, scaled(b, -1.));
            let dot = |a: Point, b: Point| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            // The areas of a closed body, each along the way out of it, add up to nothing.
            let mut sum = [0.; 3];
            let mut top = 0_f32;
            for face in &faces {
                for pair in face[1..].windows(2) {
                    let area = cross(minus(pair[0], face[0]), minus(pair[1], face[0]));
                    assert!(dot(area, minus(face[0], shard.foot)) >= -1e-6);
                    sum = add(sum, area);
                }
                for &p in face {
                    top = top.max(dot(minus(p, shard.foot), shard.axis));
                }
            }
            let long = shard.tall;
            let least = 2e-5 + 1e-3 * long * long;
            assert!(sum.iter().all(|v| v.abs() < least), "{sum:?}");
            assert!((top / long - 1.).abs() < 0.12, "{top} of {long}");
        }
    }
}
