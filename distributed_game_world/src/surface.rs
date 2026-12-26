//! Seamless substrate maps. Pigment, wrapped gradients and crevice occlusion
//! share one periodic relief field so the texture still reads under relighting.

use super::variation;

pub const SIDE: usize = 256;

pub struct Surface {
    pub pigment: Vec<u8>,
    pub normals: Vec<u8>,
    /// Occlusion, roughness and metalness in RGB.
    pub orm: Vec<u8>,
}

fn noise(seed: u32, x: f32, y: f32, frequency: u32) -> f32 {
    let (x, y) = (x * frequency as f32, y * frequency as f32);
    let sample = |dx, dy| {
        let i = (x as u32 + dx) % frequency;
        let j = (y as u32 + dy) % frequency;
        (variation(seed ^ i ^ (j << 16)) >> 8) as f32 / 16777216.
    };
    let blend = |a: f32, b: f32, t: f32| a + (b - a) * t * t * (3. - 2. * t);
    blend(
        blend(sample(0, 0), sample(1, 0), x.fract()),
        blend(sample(0, 1), sample(1, 1), x.fract()),
        y.fract(),
    )
}

fn relief(seed: u32, x: f32, y: f32) -> f32 {
    let a = noise(seed, x, y, 6);
    let b = noise(seed ^ 17, x, y, 21);
    let grit = noise(seed ^ 93, x, y, 108);
    let veins = (noise(seed ^ 145, x, y, 12) - 0.5).abs();
    0.30 * a
        + 0.26 * b
        + 0.15 * grit
        + 0.18 * (veins * 12.).min(1.)
        + 0.11 * (grit * 6. - 4.).clamp(0., 1.)
}

/// Bake a tile of mineral grains and eroded seams. All channels are linear.
pub fn substrate(seed: u32) -> Surface {
    let len = SIDE * SIDE;
    let heights: Vec<_> = (0..len)
        .map(|i| {
            relief(
                seed,
                (i % SIDE) as f32 / SIDE as f32,
                (i / SIDE) as f32 / SIDE as f32,
            )
        })
        .collect();
    let mut out = Surface {
        pigment: Vec::with_capacity(4 * len),
        normals: Vec::with_capacity(4 * len),
        orm: Vec::with_capacity(4 * len),
    };
    for (i, &h) in heights.iter().enumerate() {
        let at = |dx: isize, dy: isize| {
            let x = (i % SIDE).wrapping_add_signed(dx) % SIDE;
            let y = (i / SIDE).wrapping_add_signed(dy) % SIDE;
            heights[x + y * SIDE]
        };
        let nx = 1.45 * (at(-1, 0) - at(1, 0));
        let ny = 1.45 * (at(0, 1) - at(0, -1));
        let inv = 1. / (1. + nx * nx + ny * ny).sqrt();
        let mut occlusion = 0.;
        for r in [1, 3, 8] {
            occlusion += ((at(r, 0) + at(0, r) + at(-r, 0) + at(0, -r)) * 0.25 - h).max(0.);
        }
        let tone = 152. + h * 126.;
        out.pigment
            .extend([tone as u8, (tone + 3.) as u8, (tone - 7.) as u8, 255]);
        out.normals.extend([
            (127.5 + nx * inv * 127.5) as u8,
            (127.5 + ny * inv * 127.5) as u8,
            (127.5 + inv * 127.5) as u8,
            255,
        ]);
        out.orm.extend([
            (255. - occlusion * 140.) as u8,
            (145. + h * 98.) as u8,
            0,
            255,
        ]);
    }
    out
}

/// River-worn pebbles and mineral grit. RG carries signed normals in the
/// plane of the bank. B records relief and A the stone value or its contact
/// shadow. Stamp across both edges so even the largest stones wrap cleanly.
pub fn alluvium(seed: u32) -> Vec<u8> {
    let mut tile = vec![[128, 128, 0, 128]; SIDE * SIDE];
    let n = SIDE as f32;
    for i in 0..950_u32 {
        let key = variation(i ^ seed);
        let random = |salt: u32| (variation(key ^ salt) >> 8) as f32 / 16_777_216.;
        let x = n * random(1);
        let y = n * random(2);
        let clustering = noise(seed, x / n, y / n, 5);
        if clustering < 0.12 + 0.36 * random(3) {
            continue;
        }
        let radius = if i < 92 {
            3.6 + random(4) * 5.4
        } else {
            0.74 + random(4).powi(3) * 2.42
        };
        let width = radius * (0.46 + random(5) * 0.54);
        let (sn, cs) = (random(6) * std::f32::consts::TAU).sin_cos();
        let bound = (radius * 1.48).ceil() as i32;
        let value = 59. + random(7) * 174.;
        for dy in -bound..=bound {
            for dx in -bound..=bound {
                let px = x.floor() as i32 + dx;
                let py = y.floor() as i32 + dy;
                let u = px as f32 + 0.5 - x;
                let v = py as f32 + 0.5 - y;
                let a = (cs * u + sn * v) / radius;
                let b = (-sn * u + cs * v) / width;
                // Slightly flattened, chipped ends on a rounded ellipse.
                let d2 = (a * a + b * b) * (1. + 0.11 * a * b - 0.14 * a);
                if d2 > 2.08 {
                    continue;
                }
                let at = py.rem_euclid(SIDE as i32) as usize * SIDE
                    + px.rem_euclid(SIDE as i32) as usize;
                let texel = &mut tile[at];
                if d2 >= 1. {
                    if texel[2] == 0 {
                        texel[3] = texel[3].min((61. + (d2 - 1.) * 65.) as u8);
                    }
                    continue;
                }
                let z = (1. - d2).sqrt().min(0.84);
                let rise = (z * (0.74 + 0.03 * radius) * 255.) as u8;
                if rise <= texel[2] {
                    continue;
                }
                let bevel = (1.23 - z) * 106.;
                *texel = [
                    (127.5 + bevel * (cs * a - sn * b)) as u8,
                    (127.5 + bevel * (sn * a + cs * b)) as u8,
                    rise,
                    value as u8,
                ];
            }
        }
    }
    tile.into_flattened()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alluvium_produces_reproducible_stones_and_crevices() {
        let tile = alluvium(13);
        assert_eq!(tile.len(), SIDE * SIDE * 4);
        assert_eq!(tile, alluvium(13));
        assert_ne!(tile, alluvium(29));
        let (texels, _) = tile.as_chunks::<4>();
        let stones = texels.iter().filter(|p| p[2] > 64).count();
        assert!((2200..13500).contains(&stones), "{stones} central texels");
        assert!(texels.iter().any(|p| p[2] == 0 && p[3] < 100));
        for c in 0..2 {
            assert!(texels.iter().any(|p| p[c] > 200 && p[2] > 0));
            assert!(texels.iter().any(|p| p[c] < 50 && p[2] > 0));
        }
    }

    #[test]
    fn relief_tiles_and_maps_share_the_same_raster() {
        for i in 0..SIDE {
            let u = i as f32 / SIDE as f32;
            assert_eq!(relief(9, u, 0.), relief(9, u, 1.));
            assert_eq!(relief(9, 0., u), relief(9, 1., u));
        }
        let s = substrate(9);
        for map in [s.pigment, s.normals, s.orm] {
            assert_eq!(map.len(), 4 * SIDE * SIDE);
        }
    }
}
