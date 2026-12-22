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

#[cfg(test)]
mod tests {
    use super::*;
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
