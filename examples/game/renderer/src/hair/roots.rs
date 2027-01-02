//! Where short hairs stand in the skin of a face: brows, lashes and the stubs of a beard. They
//! go where that skin goes, so a model need not say how each of them moves.
use super::beard::Follicle;
use glam::Vec3;

/// The height of a slice through the skin, in metres.
const SLICE: f32 = 0.004;

/// For each corner of some hairs, the skin under the root of its own hair. Hairs are apart
/// from each other in `index`, and `along` is the least at a root.
pub fn under(
    points: &[Vec3],
    along: &[f32],
    index: &[u32],
    skin: &[Vec3],
    sides: &[u32],
) -> Vec<Follicle> {
    let mut of: Vec<usize> = (0..points.len()).collect();
    for t in index.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| first(&mut of, i as usize));
        let least = a.min(b).min(c);
        for i in [a, b, c] {
            of[i] = least;
        }
    }
    // The least `along` of each hair, and the sum and number of the corners there.
    let mut roots = vec![(f32::MAX, Vec3::ZERO, 0.); points.len()];
    for (i, (&p, &along)) in points.iter().zip(along).enumerate() {
        let root = &mut roots[first(&mut of, i)];
        if along < root.0 {
            *root = (along, Vec3::ZERO, 0.);
        }
        if along == root.0 {
            root.1 += p;
            root.2 += 1.;
        }
    }
    let slices = Slices::new(skin, sides);
    let mut known = vec![None; points.len()];
    (0..points.len())
        .map(|i| {
            let hair = first(&mut of, i);
            let (_, sum, count) = roots[hair];
            *known[hair].get_or_insert_with(|| slices.closest(sum / count))
        })
        .collect()
}

/// The corner that stands for all that are joined to one.
fn first(of: &mut [usize], mut i: usize) -> usize {
    while of[i] != i {
        of[i] = of[of[i]];
        i = of[i];
    }
    i
}

/// The triangles of a skin by their heights.
struct Slices<'a> {
    skin: &'a [Vec3],
    sides: &'a [[u32; 3]],
    low: f32,
    /// The numbers of the triangles that reach into each slice.
    within: Vec<Vec<u32>>,
}

impl<'a> Slices<'a> {
    fn new(skin: &'a [Vec3], sides: &'a [u32]) -> Self {
        let sides = sides.as_chunks::<3>().0;
        let low = skin.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let mut within: Vec<Vec<u32>> = Vec::new();
        for (n, side) in sides.iter().enumerate() {
            let y = side.map(|i| skin[i as usize].y);
            let [from, to] = [f32::min, f32::max].map(|f| (f(f(y[0], y[1]), y[2]) - low) / SLICE);
            if within.len() <= to as usize {
                within.resize(to as usize + 1, Vec::new());
            }
            for slice in &mut within[from as usize..=to as usize] {
                slice.push(n as u32);
            }
        }
        Self {
            skin,
            sides,
            low,
            within,
        }
    }

    fn closest(&self, p: Vec3) -> Follicle {
        let mut best = (f32::MAX, ([0; 3], [1., 0., 0.]));
        let height = (p.y - self.low) / SLICE;
        for away in 0..self.within.len() as i32 {
            // All that is left is farther up or down than what there is.
            if ((away - 1).max(0) as f32 * SLICE).powi(2) > best.0 {
                break;
            }
            for slice in [height as i32 - away, height as i32 + away] {
                let some = usize::try_from(slice).ok().and_then(|i| self.within.get(i));
                for &n in some.into_iter().flatten() {
                    let of = self.sides[n as usize];
                    let corners = of.map(|i| self.skin[i as usize]);
                    let [a, b, c] = corners;
                    let out = (a.min(b).min(c) - p).max(p - a.max(b).max(c));
                    if out.max(Vec3::ZERO).length_squared() >= best.0 {
                        continue;
                    }
                    let shares = nearest(p, corners);
                    let at = a * shares[0] + b * shares[1] + c * shares[2];
                    let far = at.distance_squared(p);
                    if far < best.0 {
                        best = (far, (of, shares));
                    }
                }
            }
        }
        best.1
    }
}

/// The shares of the corners of a triangle in its point that is closest to `p`.
fn nearest(p: Vec3, [a, b, c]: [Vec3; 3]) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d, e, f) = (ab.dot(ab), ab.dot(ac), ac.dot(ac));
    let (g, h) = (ab.dot(ap), ac.dot(ap));
    let area = d * f - e * e;
    if area > 0. {
        let v = (f * g - e * h) / area;
        let w = (d * h - e * g) / area;
        if v >= 0. && w >= 0. && v + w <= 1. {
            return [1. - v - w, v, w];
        }
    }
    // Else it is on a side.
    let on = |from: Vec3, to: Vec3| {
        let way = to - from;
        let t = ((p - from).dot(way) / way.length_squared().max(1e-20)).clamp(0., 1.);
        (p.distance_squared(from + way * t), t)
    };
    let sides = [(on(a, b), [0, 1]), (on(b, c), [1, 2]), (on(c, a), [2, 0])];
    let least = |x: &((f32, f32), _), y: &((f32, f32), _)| x.0 .0.total_cmp(&y.0 .0);
    let mut shares = [0.; 3];
    if let Some(((_, t), [from, to])) = sides.into_iter().min_by(least) {
        (shares[from], shares[to]) = (1. - t, t);
    }
    shares
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig_fixture::{part, Skin};

    fn places(of: &Skin) -> Vec<Vec3> {
        of.points.iter().map(|p| p.as_vec3()).collect()
    }

    #[test]
    fn each_hair_of_a_face_has_one_root_in_the_skin() {
        for name in ["kael", "lyra"] {
            let face = part(name, "Face");
            let skin = places(&face);
            for hairs in ["Beard", "Brow_strands", "Lash"] {
                let hair = part(name, hairs);
                let points = places(&hair);
                let along: Vec<_> = hair.uv.iter().map(|uv| uv[1]).collect();
                let under = under(&points, &along, &hair.index, &skin, &face.index);
                for t in hair.index.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| under[i as usize]);
                    assert!(a == b && b == c, "{name} {hairs}");
                }
                for (i, (of, shares)) in under.iter().enumerate() {
                    if along[i] > 0. {
                        continue;
                    }
                    let parts = of.iter().zip(shares);
                    let at: Vec3 = parts.map(|(&i, &share)| skin[i as usize] * share).sum();
                    let far = points[i].distance(at);
                    assert!(far < 0.001, "{name} {hairs}: {far} m from the skin");
                }
            }
        }
    }

    #[test]
    fn the_closest_point_of_a_triangle_may_be_on_its_side_or_at_a_corner() {
        let [a, b, c] = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let at = |x, y| nearest(Vec3::new(x, y, 1.), [a, b, c]);
        assert_eq!(at(0.25, 0.25), [0.5, 0.25, 0.25]);
        assert_eq!(at(0.5, -2.), [0.5, 0.5, 0.]);
        assert_eq!(at(1., 1.), [0., 0.5, 0.5]);
        assert_eq!(at(-1., -1.), [1., 0., 0.]);
        // A triangle without an area has sides.
        assert_eq!(nearest(Vec3::X, [a, a, b]), [0., 0., 1.]);
    }
}
