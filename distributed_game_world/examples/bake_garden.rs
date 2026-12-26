//! Bake the sowing menu directly from the native plant meshes, including
//! roots and tubers. A small orthographic depth buffer keeps this usable in
//! the same headless build as the material library.
use distributed_game_world::botany::{self, Detail, Harvest, Mesh, Organ, Root};
use glam::{Mat3, Vec2, Vec3};
use image::{Rgba, RgbaImage};

const SIZE: u32 = 112;
const COLUMNS: u32 = 8;
const SAMPLES: u32 = 4;

fn specimen(id: u8) -> Mesh {
    let species = botany::garden_seed_species(id).expect("registered seed");
    let mut root = Root::new(species, [0.; 3], botany::cell_seed(923, id.into(), 56));
    root.state.cultivated = true;
    root.state.maturity = 0.92;
    root.state.underground = species.info().harvest == Harvest::Lift;
    botany::get_plant_data(&root, Detail::Macro)
}

#[derive(Clone, Copy, Default)]
struct Sample {
    depth: f32,
    color: Vec3,
    produce: bool,
}

fn raster(mesh: &Mesh, tilt: f32, turn: f32, width: usize) -> Vec<Sample> {
    let view = Mat3::from_rotation_x(tilt) * Mat3::from_rotation_y(turn);
    let mut points: Vec<_> = mesh
        .positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|v| view * Vec3::from(*v))
        .collect();
    let low = points
        .iter()
        .copied()
        .fold(Vec3::splat(f32::INFINITY), Vec3::min);
    let high = points
        .iter()
        .copied()
        .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
    let span = (high - low).truncate().max_element().max(0.001);
    for v in &mut points {
        *v = (*v - (low + high) * 0.5) * (0.91 * width as f32 / span)
            + Vec3::new(0.5, 0.5, 2.) * width as f32;
    }
    let colors = mesh.colors.as_chunks::<3>().0;
    let mut pixels = vec![Sample::default(); width * width];
    let sun = Vec3::new(-0.54, 0.69, 0.48);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let indices = tri.map(|i| i as usize);
        let [a, b, c] = indices.map(|i| points[i]);
        let cross = (b - a).cross(c - a);
        if cross.z.abs() < 1e-6 {
            continue;
        }
        let n = cross.normalize() * cross.z.signum();
        let light = 0.39 + 0.98 * n.dot(sun).max(0.) + 0.16 * (1. - n.z);
        let [ca, cb, cc] = indices.map(|i| Vec3::from(colors[i]) * light);
        let produce = matches!(
            mesh.organs[indices[0]],
            Organ::Fruit | Organ::Tuber | Organ::Root | Organ::Head
        );
        let bounds = |p: Vec3| {
            p.truncate()
                .clamp(Vec2::ZERO, Vec2::splat((width - 1) as f32))
                .as_uvec2()
        };
        let start = bounds(a.min(b).min(c));
        let end = bounds(a.max(b).max(c));
        let u = (b - a).truncate();
        let v = (c - a).truncate();
        for y in start.y..=end.y {
            for x in start.x..=end.x {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                let s = p.perp_dot(v) / cross.z;
                let t = u.perp_dot(p) / cross.z;
                let r = 1. - s - t;
                if r.min(s).min(t) < 0. {
                    continue;
                }
                let depth = a.z * r + b.z * s + c.z * t;
                let pixel = &mut pixels[(width - 1 - y as usize) * width + x as usize];
                if depth > pixel.depth {
                    *pixel = Sample {
                        depth,
                        color: ca * r + cb * s + cc * t,
                        produce,
                    };
                }
            }
        }
    }
    pixels
}

fn portrait(mesh: &Mesh) -> RgbaImage {
    // Prefer a view of the edible organs with a full silhouette. Head crops
    // need a higher viewpoint than upright fruit stalks and exposed roots.
    let (tilt, turn) = [0.20, 0.54, 0.87]
        .into_iter()
        .flat_map(|pitch| (0..6).map(move |i| (pitch, i as f32 * std::f32::consts::TAU / 6.)))
        .max_by_key(|&(pitch, yaw)| {
            raster(mesh, pitch, yaw, 48)
                .iter()
                .map(|p| usize::from(p.depth > 0.) + 3 * usize::from(p.produce))
                .sum::<usize>()
        })
        .unwrap();
    let width = (SIZE * SAMPLES) as usize;
    let pixels = raster(mesh, tilt, turn, width);
    RgbaImage::from_fn(SIZE, SIZE, |x, y| {
        let mut total = Vec3::ZERO;
        let mut n = 0;
        for iy in y * SAMPLES..(y + 1) * SAMPLES {
            for ix in x * SAMPLES..(x + 1) * SAMPLES {
                let i = iy as usize * width + ix as usize;
                let p = pixels[i];
                if p.depth > 0. {
                    let occlusion = [4, 8, 12]
                        .into_iter()
                        .map(|s| {
                            // Look toward the key light, along the depth of the crown.
                            if iy < s || ix < s {
                                return 0.;
                            }
                            let other = pixels[i - s as usize * (width + 1)];
                            (other.depth - p.depth - s as f32 * 0.7).clamp(0., 2.) * 0.081
                        })
                        .sum::<f32>();
                    total += p.color * (1. - occlusion);
                    n += 1;
                }
            }
        }
        let pigment = total / n.max(1) as f32;
        let mid = pigment.dot(Vec3::new(0.21, 0.72, 0.07));
        let [r, g, b] = (pigment * 1.16 - Vec3::splat(mid * 0.16))
            .to_array()
            .map(|v| (255. * v.clamp(0., 1.).powf(1. / 1.94)).round() as u8);
        Rgba([
            r,
            g,
            b,
            ((n * 255 + SAMPLES * SAMPLES / 2) / (SAMPLES * SAMPLES)) as u8,
        ])
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("expected output PNG path")?;
    let mut sheet = RgbaImage::new(SIZE * COLUMNS, SIZE * 4);
    for id in 1..=31 {
        let p = u32::from(id - 1);
        let tile = portrait(&specimen(id));
        image::imageops::replace(
            &mut sheet,
            &tile,
            i64::from((p % COLUMNS) * SIZE),
            i64::from((p / COLUMNS) * SIZE),
        );
    }
    use image::{
        codecs::png::{CompressionType, FilterType, PngEncoder},
        ImageEncoder,
    };
    let out = std::io::BufWriter::new(std::fs::File::create(path)?);
    PngEncoder::new_with_quality(out, CompressionType::Best, FilterType::Adaptive).write_image(
        sheet.as_raw(),
        sheet.width(),
        sheet.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_seed_yields_a_legible_specimen_with_clear_margins() {
        for id in 1..=31 {
            let tile = portrait(&specimen(id));
            let mut coverage = 0;
            for (x, y, p) in tile.enumerate_pixels() {
                if p[3] != 0 {
                    assert!(
                        (2..SIZE - 2).contains(&x) && (2..SIZE - 2).contains(&y),
                        "seed {id}"
                    );
                    coverage += 1;
                }
            }
            assert!(coverage > 500, "seed {id} covers only {coverage} pixels");
        }
    }
}
