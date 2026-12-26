//! Project three radial mountain ranges into a cylindrical relief map.
//! The camera and specular rays share this small field. Colour, solar aspect,
//! snow and aerial perspective remain live when the clock or weather changes.
use crate::{fraction, smooth};
use std::f32::consts::TAU;

pub const COLUMNS: usize = 2048;
pub const ROWS: usize = 144;
/// Maximum tangent of elevation, measured from the local horizon.
pub const TOP: f32 = 0.42;
const RINGS: usize = 64;

/// Cubic interpolation around a closed loop of seeded knots.
fn noise(seed: u32, azimuth: f32, knots: i32) -> f32 {
    let x = azimuth * knots as f32;
    let k = x.floor() as i32;
    let value = |i: i32| fraction(seed ^ (i.rem_euclid(knots) as u32).wrapping_mul(0x9e3779b9));
    let t = x - x.floor();
    value(k) + (value(k + 1) - value(k)) * (t * t * (3. - 2. * t))
}

/// A rough elevation field in azimuth and radial distance. Interleaving
/// the cell centres and edge midpoints lets two flanks meet at a spur
/// without extruding the skyline straight down to the valley.
fn erosion(seed: u32) -> Vec<f32> {
    let mut heights = vec![0.; COLUMNS * (RINGS + 1)];
    let at = |x: usize, y: usize| y * COLUMNS + x % COLUMNS;
    let displacement = |i: usize| 2. * fraction((i as u32) ^ seed) - 1.;
    let mut size = RINGS;
    for row in [0, RINGS] {
        for x in (0..COLUMNS).step_by(size) {
            let i = at(x, row);
            heights[i] = displacement(i);
        }
    }
    let mut gain = 0.97;
    while size >= 2 {
        let h = size / 2;
        for y in (h..RINGS).step_by(size) {
            for x in (h..COLUMNS).step_by(size) {
                let i = at(x, y);
                let corners = heights[at(x - h, y - h)]
                    + heights[at(x + h, y - h)]
                    + heights[at(x - h, y + h)]
                    + heights[at(x + h, y + h)];
                heights[i] = corners * 0.25 + gain * displacement(i);
            }
        }
        for y in (0..=RINGS).step_by(h) {
            for x in (if y % size == 0 { h } else { 0 }..COLUMNS).step_by(size) {
                let i = at(x, y);
                let mut total = heights[at(x + COLUMNS - h, y)] + heights[at(x + h, y)];
                if y > 0 {
                    total += heights[at(x, y - h)];
                }
                if y < RINGS {
                    total += heights[at(x, y + h)];
                }
                let count = if y == 0 || y == RINGS { 3. } else { 4. };
                heights[i] = total / count + gain * 0.70 * displacement(i);
            }
        }
        gain *= 0.52;
        size = h;
    }
    heights
}

/// RGBA8 in row-major order, bottom to top. Red stores the signed tangent
/// component of the normal remapped to 0..1, green its up component, blue
/// the exposure of the rock and alpha the normalized range. Zero alpha is sky.
pub fn relief(seed: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; COLUMNS * ROWS * 4];
    let valley: Vec<_> = (0..COLUMNS)
        .map(|i| {
            let u = i as f32 / COLUMNS as f32;
            0.43 + 0.69 * smooth(0.13, 0.81, noise(seed ^ 0x6847, u, 4))
        })
        .collect();
    // Front to back inside each range, far ranges first. A second
    // mountain only covers the first where its projected slope is higher.
    for (chain, (near, far, lift, scale)) in [
        (0.68, 0.98, 0.09, 0.28),
        (0.39, 0.65, 0.03, 0.27),
        (0.17, 0.37, 0.008, 0.16),
    ]
    .into_iter()
    .enumerate()
    {
        let salt = seed ^ [0x213cc41b, 0xfebda953, 0x53a9ba6d][chain];
        let detail = erosion(salt);
        let profiles: Vec<_> = (0..COLUMNS)
            .map(|i| {
                let u = i as f32 / COLUMNS as f32;
                0.43 * noise(salt ^ 91, u, 7)
                    + 0.26 * noise(salt ^ 302, u, 15)
                    + 0.21 * (1. - (noise(salt ^ 791, u, 23) * 2. - 1.).abs())
            })
            .collect();
        let mut previous = vec![-0.025; COLUMNS];
        let mut next = vec![0.; COLUMNS];
        let mut line = vec![0usize; COLUMNS];
        let step = (far - near) / RINGS as f32;
        for ring in 1..=RINGS {
            let t = ring as f32 / RINGS as f32;
            let radius = near + step * ring as f32;
            for (i, p) in profiles.iter().enumerate() {
                let trail = detail[ring * COLUMNS + i];
                let relief = 0.46 * (0.52 - (trail - 0.1).abs());
                let base = lift + scale * (p + 0.04 + relief);
                let curve = t * (1.22 - 0.22 * t);
                next[i] = radius * (-0.023 * (1. - curve) + curve * base * valley[i]);
            }
            for i in 0..COLUMNS {
                let visible =
                    (next[i] / radius * (ROWS as f32 / TOP) + 0.5).clamp(0., ROWS as f32) as usize;
                if line[i] >= visible {
                    continue;
                }
                let slope = (next[i] - previous[i]) / step;
                let lateral = (next[(i + 1) % COLUMNS] - next[(i + COLUMNS - 1) % COLUMNS])
                    * (COLUMNS as f32 / (2. * TAU * radius));
                let inv = 1. / (1. + slope * slope + lateral * lateral).sqrt();
                let shade = (0.77 - 0.52 * detail[ring * COLUMNS + i].abs()
                    + 0.24 * (fraction(salt ^ (ring * COLUMNS + i) as u32) - 0.5))
                    .clamp(0., 1.);
                let texel =
                    [0.5 - 0.5 * lateral * inv, inv, shade, radius].map(|v| (255. * v + 0.5) as u8);
                for y in line[i]..visible {
                    let at = 4 * (y * COLUMNS + i);
                    pixels[at..at + 4].copy_from_slice(&texel);
                }
                line[i] = visible;
            }
            std::mem::swap(&mut previous, &mut next);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_wraps_and_projects_without_floating_pixels() {
        for n in [7, 72, 349] {
            assert_eq!(noise(995, 0., n), noise(995, 1., n));
            assert!((noise(995, -0.005, n) - noise(995, 0.995, n)).abs() < 0.00005);
        }
        let result = relief(18);
        assert_eq!(result.len(), 4 * COLUMNS * ROWS);
        assert_eq!(result, relief(18));
        assert_ne!(result, relief(39));
        let mut high = 0;
        let mut low = ROWS;
        for i in 0..COLUMNS {
            let range = |r| result[4 * (r * COLUMNS + i) + 3];
            let limit = (0..ROWS).find(|&r| range(r) == 0).unwrap();
            low = low.min(limit);
            high = high.max(limit);
            assert!(limit > 0 && (limit..ROWS).all(|r| range(r) == 0));
            assert!((1..limit).all(|r| range(r) >= range(r - 1)));
        }
        assert!(high > low + ROWS / 3);
    }
}
