//! A mason's shapes. A solid tells how far a place lies outside of it (m, less
//! than 0 within), so solids can be joined and cut out of one another with an
//! edge as round as one likes. `skin` then lays a mesh over it.
use game_sim::grid::hash32;
use glam::{vec3, Quat, Vec3};

pub(crate) struct Solid {
    /// It lies between these.
    pub ends: [Vec3; 2],
    far: Box<dyn Fn(Vec3) -> f32>,
}

/// The greater of two, and round where they are alike.
fn meet(a: f32, b: f32, round: f32) -> f32 {
    let h = (round - (a - b).abs()).max(0.);
    a.max(b) + h * h / (4. * round.max(1e-6))
}

impl Solid {
    fn new(ends: [Vec3; 2], far: impl Fn(Vec3) -> f32 + 'static) -> Self {
        Self {
            ends,
            far: Box::new(far),
        }
    }

    pub fn far(&self, p: Vec3) -> f32 {
        (self.far)(p)
    }

    pub fn egg(at: Vec3, radii: Vec3) -> Self {
        Self::new([at - radii, at + radii], move |p| {
            let q = (p - at) / radii;
            let long = q.length();
            // Right at the skin, and close to that around it.
            long * (long - 1.) / (q / radii).length().max(1e-4)
        })
    }

    pub fn ball(at: Vec3, radius: f32) -> Self {
        Self::egg(at, Vec3::splat(radius))
    }

    /// A block with edges that round. `half` is half of what it measures.
    pub fn block(at: Vec3, half: Vec3, round: f32) -> Self {
        Self::new([at - half, at + half], move |p| {
            let q = (p - at).abs() - half + round;
            q.max(Vec3::ZERO).length() + q.max_element().min(0.) - round
        })
    }

    /// From one ball to another one, and between them hewn to eight sides, as far
    /// as nothing turns there.
    pub fn limb(a: Vec3, wide: f32, b: Vec3, end: f32) -> Self {
        let ends = [(a - wide).min(b - end), (a + wide).max(b + end)];
        Self::new(ends, move |p| {
            let along = b - a;
            let t = ((p - a).dot(along) / along.length_squared()).clamp(0., 1.);
            let q = p - a - t * along;
            let [x, z] = [q.x.abs(), q.z.abs()];
            let hewn = x.max(z).max(0.74 * (x + z)).max(q.y.abs());
            let far = q.length() + (5. * t * (1. - t)).min(1.) * (hewn - q.length());
            far - wide - t * (end - wide)
        })
    }

    /// A slab or a drum between two heights, as wide as `half` says at each. Its
    /// outline goes from round (2) to square (8).
    pub fn drum(
        foot: Vec3,
        wide: [f32; 2],
        top: Vec3,
        end: [f32; 2],
        square: f32,
        round: f32,
    ) -> Self {
        let [lo, hi] = [wide, end].map(|[x, z]| vec3(x, 0., z));
        let ends = [(foot - lo).min(top - hi), (foot + lo).max(top + hi)];
        Self::new(ends, move |p| {
            let t = ((p.y - foot.y) / (top.y - foot.y)).clamp(0., 1.);
            let (at, half) = (foot.lerp(top, t), lo.lerp(hi, t));
            let q = vec3((p.x - at.x) / half.x, 0., (p.z - at.z) / half.z).abs();
            let long = (q.x.powf(square) + q.z.powf(square)).powf(1. / square);
            let side = (long - 1.) * half.x.min(half.z);
            meet(side, (foot.y - p.y).max(p.y - top.y), round)
        })
    }

    pub fn and(self, other: Self, round: f32) -> Self {
        let ends = [
            self.ends[0].min(other.ends[0]),
            self.ends[1].max(other.ends[1]),
        ];
        Self::new(ends, move |p| -meet(-self.far(p), -other.far(p), round))
    }

    pub fn less(self, other: Self, round: f32) -> Self {
        Self::new(self.ends, move |p| meet(self.far(p), -other.far(p), round))
    }

    /// All of it on this side of a plane that goes through `at`.
    pub fn cut(self, at: Vec3, out: Vec3, round: f32) -> Self {
        let mut ends = self.ends;
        for (k, v) in out.to_array().into_iter().enumerate() {
            if v.abs() > 0.999 {
                let end = &mut ends[usize::from(v > 0.)][k];
                *end = if v > 0. {
                    end.min(at[k])
                } else {
                    end.max(at[k])
                };
            }
        }
        Self::new(ends, move |p| meet(self.far(p), (p - at).dot(out), round))
    }

    /// Turned about a place.
    pub fn turned(self, at: Vec3, turn: Quat) -> Self {
        let mut ends = [Vec3::INFINITY, Vec3::NEG_INFINITY];
        for k in 0..8 {
            let corner = vec3(
                self.ends[k & 1].x,
                self.ends[k >> 1 & 1].y,
                self.ends[k >> 2].z,
            );
            let q = at + turn * (corner - at);
            ends = [ends[0].min(q), ends[1].max(q)];
        }
        let back = turn.inverse();
        Self::new(ends, move |p| self.far(at + back * (p - at)))
    }

    /// The same on both sides of the middle (z).
    pub fn paired(self) -> Self {
        let wide = self.ends[0].z.abs().max(self.ends[1].z.abs());
        let ends = [self.ends[0].with_z(-wide), self.ends[1].with_z(wide)];
        Self::new(ends, move |p| self.far(p.with_z(p.z.abs())))
    }

    /// Moved in or out by some measure that differs from place to place (m).
    pub fn worked(self, by: impl Fn(Vec3) -> f32 + 'static) -> Self {
        Self::new(self.ends, move |p| self.far(p) + by(p))
    }

    /// No hand and no weather leaves a face even.
    pub fn weathered(self, much: f32) -> Self {
        self.worked(move |p| {
            let a = (p.x * 31. + 1.7 * (p.y * 19.).sin()).sin();
            let b = (p.y * 27. + 1.3 * (p.z * 23.).sin()).sin();
            let c = (p.z * 29. + 1.9 * (p.x * 17.).sin()).sin();
            much * (a + b + c) / 3.
        })
    }

    /// Dressed to flat faces that lie about `apart` from one another (m), and up to
    /// `deep` under what was round. They meet in edges.
    pub fn hewn(self, seed: u32, apart: f32, deep: f32) -> Self {
        let mut faces: Vec<(Vec3, Vec3)> = Vec::new();
        for i in 0..300 {
            let [_, at] = self.place(seed, i, 1.);
            if faces.iter().all(|(other, _)| other.distance(at) > apart) {
                faces.push((at, self.out(at, 0.3 * apart)));
            }
        }
        Self::new(self.ends, move |p| {
            let far = self.far(p);
            if far.abs() > 4. * deep {
                return far;
            }
            let near = faces.iter().filter(|(at, _)| at.distance(p) < apart);
            let flat = near.map(|(at, out)| (p - at).dot(*out) + deep);
            // Where it is hollow a flat face would go in too far.
            flat.fold(far, f32::max).min(far + 1.5 * deep)
        })
    }

    /// One of many places on its skin: which way from its middle, and where. With
    /// less `even` more of them are at the ends than in the middle.
    fn place(&self, seed: u32, i: u32, even: f32) -> [Vec3; 2] {
        let middle = 0.5 * (self.ends[0] + self.ends[1]);
        let half = 0.5 * (self.ends[1] - self.ends[0]);
        let way = [0, 1, 2].map(|k| {
            let v = f32::from(hash32(hash32(seed) ^ (i * 3 + k)) as u16) / 32768. - 1.;
            v.signum() * v.abs().powf(even)
        });
        let way = (Vec3::from(way) * half).normalize_or(Vec3::Y);
        // In from afar, until it is there.
        let mut at = middle + half.length() * way;
        for _ in 0..24 {
            let far = self.far(at);
            if far < 0.001 {
                break;
            }
            at -= way * far * 0.8;
        }
        [way, at]
    }

    /// Without what broke off it: a few flakes, about as deep as `size` (m), in
    /// places that `seed` picks. A flake is wide and hollow, like the face of a
    /// broken bottle.
    pub fn broken(self, seed: u32, count: u32, size: f32) -> Self {
        let bites = (0..count).map(|i| {
            let [way, at] = self.place(seed, i, 0.5);
            let deep = size * (0.6 + 0.8 * f32::from(hash32(seed ^ i) as u8) / 255.);
            (at + 5. * deep * way, 6. * deep)
        });
        let bites = bites.collect();
        self.bitten(bites)
    }

    /// Without these balls.
    pub fn bitten(self, bites: Vec<(Vec3, f32)>) -> Self {
        Self::new(self.ends, move |p| {
            // A break is rough, and its edge is sharp.
            let rough = 0.03 * (p.x * 63.).sin() * (p.y * 51.).sin() * (p.z * 57.).sin();
            bites.iter().fold(self.far(p), |far, &(at, size)| {
                far.max(size * (1. + rough) - (p - at).length())
            })
        })
    }

    /// The way out of it.
    pub fn out(&self, p: Vec3, step: f32) -> Vec3 {
        let [x, y, z] =
            [Vec3::X, Vec3::Y, Vec3::Z].map(|a| self.far(p + a * step) - self.far(p - a * step));
        vec3(x, y, z).normalize_or(Vec3::Y)
    }

    /// Corners and triangles, no further apart than `cell` (m), and closer where
    /// it is thin: one corner to each box of a grid that the skin goes through,
    /// and moved onto the skin.
    pub fn skin(&self, cell: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
        let cell = (0.42 * (self.ends[1] - self.ends[0])).min(Vec3::splat(cell));
        let small = cell.min_element();
        let from = self.ends[0] - 1.5 * cell;
        let size = ((self.ends[1] - from) / cell + 1.5).ceil().as_uvec3();
        let [w, h, d] = [size.x, size.y, size.z].map(|n| n as usize + 1);
        let index = |x: usize, y: usize, z: usize| x + w * (y + h * z);
        let place = |x: usize, y: usize, z: usize| from + cell * vec3(x as f32, y as f32, z as f32);
        let mut far = Vec::with_capacity(w * h * d);
        for z in 0..d {
            for y in 0..h {
                far.extend((0..w).map(|x| self.far(place(x, y, z))));
            }
        }
        let steps = [1, w, w * h];
        // Where the edges of the grid go through the skin, and how it lies there.
        // Four boxes share each.
        let mut crossings = Vec::new();
        let mut crossing = vec![u32::MAX; 3 * far.len()];
        for z in 0..d - 1 {
            for y in 0..h - 1 {
                for x in 0..w - 1 {
                    let i = index(x, y, z);
                    for axis in 0..3 {
                        let [a, b] = [far[i], far[i + steps[axis]]];
                        if (a < 0.) == (b < 0.) {
                            continue;
                        }
                        let mut at = place(x, y, z);
                        at[axis] += cell[axis] * a / (a - b);
                        crossing[3 * i + axis] = crossings.len() as u32;
                        crossings.push((at, self.out(at, 0.1 * small)));
                    }
                }
            }
        }
        let mut corners = Vec::new();
        let mut here = vec![u32::MAX; far.len()];
        let mut faces = Vec::new();
        for z in 0..d - 1 {
            for y in 0..h - 1 {
                for x in 0..w - 1 {
                    let i = index(x, y, z);
                    let inside = |k: usize| far[i + k] < 0.;
                    let mut planes = [(Vec3::ZERO, Vec3::ZERO); 12];
                    let mut count = 0;
                    for axis in 0..3 {
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        for k in 0..4 {
                            let edge = i + (k & 1) * steps[u] + (k >> 1) * steps[v];
                            if let Some(&plane) = crossings.get(crossing[3 * edge + axis] as usize)
                            {
                                planes[count] = plane;
                                count += 1;
                            }
                        }
                    }
                    if count == 0 {
                        continue;
                    }
                    let planes = &planes[..count];
                    let share = 1. / count as f32;
                    let mut p = planes.iter().map(|(at, _)| at).sum::<Vec3>() * share;
                    let middle = p;
                    // Towards where all those planes meet: into an edge if there
                    // is one, so that it stays straight.
                    for _ in 0..12 {
                        let pull: Vec3 = planes.iter().map(|(at, n)| n * n.dot(at - p)).sum();
                        p += 1.5 * share * pull;
                    }
                    p = p.clamp(middle - 0.6 * cell, middle + 0.6 * cell);
                    // An edge that is round lies further in.
                    let out: Vec3 = planes.iter().map(|(_, n)| n).sum();
                    p -= self.far(p) * out.normalize_or_zero();
                    here[i] = corners.len() as u32;
                    corners.push(p);
                    // The four cubes around each edge that leaves the solid.
                    let at = [x, y, z];
                    for axis in 0..3 {
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        if at[u] == 0 || at[v] == 0 || inside(0) == inside(steps[axis]) {
                            continue;
                        }
                        let [a, b, c, d] = [
                            here[i],
                            here[i - steps[u]],
                            here[i - steps[u] - steps[v]],
                            here[i - steps[v]],
                        ];
                        // Folded along the way that stays closer to the skin, or an
                        // edge that runs askew gets teeth like a saw.
                        let off = |a: u32, b: u32| {
                            let [a, b] = [a, b].map(|i| corners[i as usize]);
                            self.far(0.5 * (a + b)).abs()
                        };
                        let [a, b, c, d] = if off(a, c) < off(b, d) {
                            [a, b, c, d]
                        } else {
                            [b, c, d, a]
                        };
                        let ways = if inside(0) {
                            [[a, b, c], [a, c, d]]
                        } else {
                            [[a, c, b], [a, d, c]]
                        };
                        faces.extend(ways);
                    }
                }
            }
        }
        (corners, faces)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skin_is_closed_and_lies_on_its_solid() {
        let round = Solid::ball(vec3(0.1, 0.3, 0.), 0.2);
        let hollow = Solid::block(Vec3::ZERO, vec3(0.3, 0.2, 0.25), 0.05).less(round, 0.03);
        let (corners, faces) = hollow.skin(0.03);
        assert!(corners.iter().all(|&p| hollow.far(p).abs() < 0.004));
        let mut edges = std::collections::BTreeMap::new();
        for f in &faces {
            for (a, b) in [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])] {
                *edges.entry((a, b)).or_insert(0) += 1;
            }
            let [a, b, c] = f.map(|i| corners[i as usize]);
            let out = (b - a).cross(c - a);
            assert!(out.dot(hollow.out((a + b + c) / 3., 0.01)) > -1e-6);
        }
        assert!(edges.keys().all(|(a, b)| edges.contains_key(&(*b, *a))));
    }
}
