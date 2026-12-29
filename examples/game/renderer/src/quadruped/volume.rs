//! A single continuous skin from the shoulder to the carpus. The ribcage,
//! neck and limbs are authored as anatomical cross sections. Join their
//! volumes before meshing. The same smooth union supplies the binding
//! weights, so the skin, pigmentation and moving shoulders stay together.
use super::mesh::{ease, mix, section, tint, Animal, Color};
use super::{Breed, CAT, GOAT};
use glam::{Vec2, Vec3};

/// Signed distance to the current elliptical cross section with rounded
/// ends. Cache one section per grid plane, outside the sampling loop.
#[derive(Clone, Copy)]
struct Section {
    center: f32,
    radii: Vec2,
    extent: f32,
}

impl Section {
    fn at(keys: &[[f32; 4]], x: f32) -> Self {
        let [_, center, r, s] = section(keys, x);
        let outside = (keys[0][0] - x).max(x - keys[keys.len() - 1][0]).max(0.);
        Self {
            center,
            radii: Vec2::new(r, s),
            extent: outside,
        }
    }

    fn distance(self, across: f32, side: f32) -> f32 {
        let radius = self.radii.min_element();
        if self.extent > 0.12 {
            return self.extent;
        }
        let q = Vec2::new(across - self.center, side) / self.radii;
        ((q.length_squared() + (self.extent / radius).powi(2)).sqrt() - 1.) * radius
    }
}

/// x is the signed distance, y and z are the leg and neck weights. What
/// remains belongs to the spine. Positive distance lies outside the skin.
fn join(a: Vec3, b: Vec3, width: f32) -> Vec3 {
    let t = (0.5 + 0.5 * (a.x - b.x) / width).clamp(0., 1.);
    let mut result = a.lerp(b, t);
    result.x -= width * t * (1. - t);
    result
}

/// Four crossings on a single face would join four quads at one edge.
/// This can happen where the surface grazes a cell at the inside of a
/// bent leg. Move the nearest of its four samples just through the skin,
/// leaving the bone weights in place on both sides of that face.
fn resolve_saddles(samples: &mut [Vec3], row: usize, plane: usize, spacing: f32) {
    // The one-cell outer border is empty on the x and y axes.
    for i in plane + row + 1..samples.len() {
        if samples[i].x.abs() > spacing * 1.5 {
            continue;
        }
        for (u, v) in [(1, row), (row, plane), (plane, 1)] {
            let face = [i, i - u, i - v, i - u - v];
            let [a, b, c, d] = face.map(|k| samples[k].x < 0.);
            if a == d && b == c && a != b {
                let mut nearest = i;
                for k in face {
                    if samples[k].x.abs() < samples[nearest].x.abs() {
                        nearest = k;
                    }
                }
                let distance = &mut samples[nearest].x;
                *distance = -(spacing * 0.01).copysign(*distance);
            }
        }
    }
}

/// UV.x is a float32 vertex attribute, shared by both skinning passes.
/// Retain the root's limb in the two low mantissa bits of the weight.
/// A raised hair, or even a normal sample, can cross a joint boundary.
pub(super) fn limb_binding(p: Vec3, weight: f32) -> f32 {
    if weight == 0. {
        return 0.;
    }
    let limb = 2 * u32::from(p.x < 0.) + u32::from(p.z < 0.);
    f32::from_bits((weight.to_bits() & !3) | limb)
}

struct Volume {
    samples: Vec<Vec3>,
    origin: Vec3,
    spacing: f32,
    dims: [usize; 3],
}

impl Volume {
    fn new(breed: Breed, detail: bool) -> Self {
        let spacing: f32 = if detail { 0.0154 } else { 0.025 };
        let side = (0.255 / spacing).ceil() as usize;
        let dims = [
            (1.09 / spacing).ceil() as usize + 2,
            (1.02 / spacing).ceil() as usize + 2,
            side + 1,
        ];
        let origin = Vec3::new(-0.49, -0.071, -(side as f32) * spacing);
        let [nx, ny, nz] = dims;
        let trunk: Vec<_> = (0..nx)
            .map(|x| Section::at(breed.ribs(), origin.x + x as f32 * spacing))
            .collect();
        let legs = [breed.limb(false), breed.limb(true)];
        let vertical: Vec<_> = (0..ny)
            .map(|n| {
                let y = origin.y + n as f32 * spacing;
                let neck = Section::at(breed.neck(), y);
                (neck, legs.each_ref().map(|leg| Section::at(leg, y)))
            })
            .collect();
        let mut samples = Vec::with_capacity(nx * ny * nz);
        // The field and weights are symmetric across the spine. Build
        // one side, including the midline, then mirror the finished samples.
        for k in 0..=side {
            let z = (k as f32 - side as f32) * spacing;
            for (j, &(neck, limbs)) in vertical.iter().enumerate() {
                let y = origin.y + j as f32 * spacing;
                let across = [false, true].map(|hind| {
                    let hip = breed.leg(hind)[0][1];
                    let tuck = 0.025 * ease(if hind { -0.015 } else { 0. }, 0.106, y - hip);
                    z.abs() - breed.half_track() + tuck
                });
                let fuse = if breed.0 == CAT { 0.06 } else { 0.075 };
                let blend = 0.012 + fuse * ease(0.19, 0.43, y);
                for (i, &ribs) in trunk.iter().enumerate() {
                    let x = origin.x + i as f32 * spacing;
                    let leg = usize::from(x < 0.);
                    let d = limbs[leg].distance(x, across[leg]);
                    let body = Vec3::new(ribs.distance(y, z), 0., 0.);
                    let neck = Vec3::new(neck.distance(x, z), 0., 1.);
                    let leg = Vec3::new(d, 1., 0.);
                    let skin = join(body, neck, 0.093);
                    samples.push(join(skin, leg, blend));
                }
            }
        }
        let plane = nx * ny;
        resolve_saddles(&mut samples, nx, plane, spacing);
        Self {
            samples,
            origin,
            spacing,
            dims,
        }
    }

    /// Surface nets. One vertex per straddling cell, at the centroid of
    /// the edge crossings. Also interpolate the weights at those crossings.
    fn contour(&self, mesh: &mut Animal) {
        let [nx, ny, nz] = self.dims;
        let stride = [1, nx, nx * ny];
        let step = [Vec3::X, Vec3::Y, Vec3::Z];
        let mut cells = vec![u32::MAX; self.samples.len()];
        let mut seam = Vec::new();
        // One bit per X sample, set inside the skin. The outer border
        // stays empty so the final bit can never start a crossing.
        assert!(nx <= u128::BITS as usize);
        let signs: Vec<u128> = self
            .samples
            .chunks_exact(nx)
            .map(|row| {
                row.iter()
                    .rev()
                    .fold(0, |mask, p| (mask << 1) | u128::from(p.x < 0.))
            })
            .collect();
        for z in 0..nz - 1 {
            let lo = ny * z;
            let hi = ny * (z + 1);
            for y in 0..ny - 1 {
                // Each column of four bits is a YZ face. Only visit a cell
                // if its two adjacent faces include both signs.
                let [a, b, c, d] = [lo + y, lo + y + 1, hi + y, hi + y + 1].map(|i| signs[i]);
                let any = a | b | c | d;
                let all = a & b & c & d;
                let mut mixed = (any | (any >> 1)) & !(all & (all >> 1));
                while mixed != 0 {
                    let x = mixed.trailing_zeros() as usize;
                    mixed &= mixed - 1;
                    let cell = nx * (y + ny * z) + x;
                    let offsets = [
                        0,
                        1,
                        nx,
                        nx + 1,
                        nx * ny,
                        nx * ny + 1,
                        nx * ny + nx,
                        nx * ny + nx + 1,
                    ];
                    let corners = offsets.map(|i| self.samples[cell + i]);
                    let negative = corners[0].x < 0.;
                    let mut vertex = Vec3::ZERO;
                    let mut weights = Vec2::ZERO;
                    let mut hits = 0.;
                    for (i, &a) in corners.iter().enumerate() {
                        let p =
                            Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32);
                        for (axis, dir) in step.into_iter().enumerate() {
                            let bit = 1 << axis;
                            let b = corners[i | bit];
                            if i & bit != 0 || (a.x < 0.) == (b.x < 0.) {
                                continue;
                            }
                            let fraction = a.x / (a.x - b.x);
                            vertex += p + dir * fraction;
                            let w = a.lerp(b, fraction);
                            weights += Vec2::new(w.y, w.z);
                            hits += 1.;
                        }
                    }
                    let index = (mesh.positions.len() / 3) as u32;
                    cells[cell] = index;
                    let p = self.origin
                        + (Vec3::new(x as f32, y as f32, z as f32) + vertex / hits) * self.spacing;
                    mesh.skin_vertex(p, weights / hits);
                    // The terminal XY plane cuts the spine and belly. Store
                    // the oriented boundary of this half of the surface.
                    if z + 2 == nz {
                        let inside = corners[4].x < 0.;
                        if (corners[5].x < 0.) != inside {
                            let b = cells[cell - nx];
                            seam.push(if inside { [index, b] } else { [b, index] });
                        }
                        if (corners[6].x < 0.) != inside {
                            let b = cells[cell - 1];
                            seam.push(if inside { [b, index] } else { [index, b] });
                        }
                    }
                    // Each edge belongs to four cells, all visited by now.
                    for axis in 0..3 {
                        if (corners[1 << axis].x < 0.) == negative {
                            continue;
                        }
                        let u = stride[(axis + 1) % 3];
                        let v = stride[(axis + 2) % 3];
                        let [b, c, d] = [cells[cell - u], cells[cell - u - v], cells[cell - v]];
                        debug_assert!(b < index && c < index && d < index);
                        let (b, d) = if negative { (b, d) } else { (d, b) };
                        let point = |n| Vec3::from_slice(&mesh.positions[3 * n as usize..]);
                        if p.distance_squared(point(c)) < point(b).distance_squared(point(d)) {
                            mesh.indices.extend([index, b, c, c, d, index]);
                        } else {
                            mesh.indices.extend([index, b, d, b, c, d]);
                        }
                    }
                }
            }
        }
        mesh.reflect(&seam);
    }
}

impl Breed {
    pub(super) fn skin_color(self, p: Vec3, leg: f32) -> Color {
        let base = self.coat(p.to_array());
        if leg <= 0. {
            return base;
        }
        let knee = self.leg(p.x < 0.)[1][1];
        let y = p.y + 0.005 * (p.z.abs() - self.half_track()) * 20.;
        let limb = self.leg_coat(y, knee);
        let shadow = 0.67 + 0.33 * ease(0.015, self.half_track(), p.z.abs());
        let ankle = 0.72 + 0.28 * ease(0.05, 0.217, y);
        mix(
            base,
            tint(limb, shadow * ankle),
            leg * ease(knee + 0.104, knee - 0.052, y),
        )
    }
}

impl Animal {
    pub(super) fn skin(&mut self) {
        Volume::new(self.breed, self.detail).contour(self);
        self.collar();
        for leg in 0..4 {
            let hip = self.breed.leg(leg >= 2);
            let x = hip[3][0];
            let z = self.breed.half_track() * if leg % 2 == 0 { 1. } else { -1. };
            if self.breed.0 == GOAT {
                self.hoof(leg, x, z);
            } else {
                self.paw(leg, x, z);
            }
        }
    }

    // The skeleton and surface are symmetric. Re-evaluate pigment at
    // reflected positions so the coat grain stays continuous over the back.
    fn reflect(&mut self, seam: &[[u32; 2]]) {
        let n = self.uv.len() / 2;
        self.positions.reserve(self.positions.len());
        self.colors.reserve(self.colors.len());
        for i in 0..n {
            let mut p = Vec3::from_slice(&self.positions[3 * i..]);
            p.z = -p.z;
            self.positions.extend(p.to_array());
            self.colors
                .extend(self.breed.skin_color(p, self.uv[2 * i] * 2.5));
        }

        self.bind_limbs(seam);
        self.uv.extend_from_within(..);
        for (w, &p) in self
            .uv
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(self.positions.as_chunks::<3>().0)
        {
            w[0] = limb_binding(p.into(), w[0]);
        }

        // Reflection reverses the winding. Bridge matching boundary
        // edges in order so every seam edge has two opposing half-edges.
        let n = n as u32;
        let end = self.indices.len();
        self.indices.reserve(end + 6 * seam.len());
        self.indices.extend_from_within(..);
        for face in self.indices[end..].as_chunks_mut::<3>().0 {
            let [a, b, c] = *face;
            *face = [a + n, c + n, b + n];
        }
        for &[a, b] in seam {
            self.indices.extend([a + n, b + n, a, b + n, b, a]);
        }
    }

    // The surface union gives a good boundary for pigment, but its steep
    // changes in influence would pull a thin strip of skin across the
    // armpit at full gallop. Diffuse limb weights along the actual surface
    // once, before growing the coat. Never reach across the gap between
    // legs. The feet and the neck keep their original bindings.
    fn bind_limbs(&mut self, seam: &[[u32; 2]]) {
        let points = self.positions.as_chunks::<3>().0;
        let uv = self.uv.as_chunks_mut::<2>().0;
        let n = uv.len();
        let mut edges = Vec::with_capacity(self.indices.len() / 2);
        let mut degree = vec![0.; n];
        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                // Visit each interior edge once. The seam is pinned below.
                if i >= j {
                    continue;
                }
                let (a, b) = (points[i as usize], points[j as usize]);
                let inv = (Vec3::from(a) - Vec3::from(b)).length().max(0.002).recip();
                degree[i as usize] += inv;
                degree[j as usize] += inv;
                // Opposing limbs must go through zero on the midline.
                let opposite = a[0] * b[0] < 0.;
                edges.push((i, j, if opposite { -inv } else { inv }));
            }
        }
        let ankles = [false, true].map(|hind| self.breed.leg(hind)[2][1]);
        let mut weights = Vec::with_capacity(n);
        let mut rate = Vec::with_capacity(n);
        for ((p, d), w) in points.iter().zip(&mut degree).zip(&*uv) {
            let h = ankles[usize::from(p[0] < 0.)];
            rate.push(1.055 * ease(h + 0.006, h + 0.056, p[1]));
            *d = d.max(1.).recip();
            weights.push(w[0]);
        }
        for &[a, _] in seam {
            rate[a as usize] = 0.;
        }
        let mut sum = vec![0.; n];
        let mut last = weights.clone();
        // Keep the diffusion radius similar at the two grid spacings.
        for _ in 0..if self.detail { 15 } else { 7 } {
            sum.fill(0.);
            for &(i, j, k) in &edges {
                let (i, j) = (i as usize, j as usize);
                sum[i] += k * weights[j];
                sum[j] += k * weights[i];
            }
            for i in 0..n {
                let step =
                    rate[i] * (degree[i] * sum[i] - weights[i]) + 0.74 * (weights[i] - last[i]);
                last[i] = weights[i];
                weights[i] = (weights[i] + step).clamp(0., 0.4 * (1. - uv[i][1]).max(0.));
            }
        }
        for (w, weight) in uv.iter_mut().zip(weights) {
            w[0] = weight;
        }
    }

    fn skin_vertex(&mut self, p: Vec3, weights: Vec2) {
        // Opposite shoulders can touch at the chest. Their weights
        // must go through zero on the midline before changing sides.
        let leg = weights.x * ease(0., 0.047, p.z.abs()) * ease(0.01, 0.092, p.x.abs());
        self.positions.extend(p.to_array());
        self.colors.extend(self.breed.skin_color(p, leg));
        self.uv
            .extend([super::mesh::BODY as f32 + 0.4 * leg, weights.y]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quadruped::DOG;
    use std::collections::HashMap;

    #[test]
    fn body_is_a_single_closed_surface_with_bound_legs() {
        for kind in [DOG, CAT, GOAT] {
            for detail in [false, true] {
                let mut animal = Animal::empty(Breed(kind), detail);
                Volume::new(animal.breed, detail).contour(&mut animal);
                let mut edges = HashMap::new();
                for &[a, b, c] in animal.indices.as_chunks::<3>().0 {
                    assert!(a != b && a != c && b != c);
                    for (i, j) in [(a, b), (b, c), (c, a)] {
                        assert!(
                            edges.insert((i, j), ()).is_none(),
                            "non-manifold edge on {kind}, detail {detail}: {:?} {:?}",
                            animal.positions.as_chunks::<3>().0[i as usize],
                            animal.positions.as_chunks::<3>().0[j as usize]
                        );
                    }
                }
                for &(i, j) in edges.keys() {
                    assert!(
                        edges.contains_key(&(j, i)),
                        "hole on {kind} {detail} at {i},{j} near {:?}",
                        animal.positions.as_chunks::<3>().0[i as usize]
                    );
                }
                // No single edge should carry most of a step from a
                // moving leg to the stationary belly.
                let binding = |i: u32| {
                    let w = animal.uv[2 * i as usize];
                    ((w.to_bits() & 3), 2.5 * w)
                };
                for &(i, j) in edges.keys() {
                    let (a, u) = binding(i);
                    let (b, v) = binding(j);
                    let change = if a == b { (u - v).abs() } else { u + v };
                    let limit = if detail { 0.24 } else { 0.41 };
                    assert!(
                        change < limit,
                        "leg weight jump {change} on {kind} at {i},{j}"
                    );
                }
                let v = animal.positions.len() / 3;
                let f = animal.indices.len() / 3;
                assert_eq!(
                    v + f,
                    edges.len() / 2 + 2,
                    "disconnected skin or handle on {kind}"
                );
                let mut feet = [0; 4];
                let mut neck = 0;
                for (p, w) in animal
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(animal.uv.as_chunks::<2>().0)
                {
                    assert!(w[0] >= 0. && w[1] >= 0. && w[0] * 2.5 + w[1] <= 1.001);
                    if w[0] > 0. {
                        let leg = 2 * u32::from(p[0] < 0.) + u32::from(p[2] < 0.);
                        assert_eq!(w[0].to_bits() & 3, leg);
                    }
                    if p[1] < 0.10 && w[0] > 0.395 {
                        feet[2 * usize::from(p[0] < 0.) + usize::from(p[2] < 0.)] += 1;
                    }
                    if w[1] > 0.9 {
                        neck += 1;
                    }
                }
                assert!(feet.iter().all(|&n| n >= 5) && neck > 8);
            }
        }
    }
}
