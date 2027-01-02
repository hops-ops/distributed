//! Conservative screen bounds for the single foreground mesh. The stock
//! and sleeves can extend behind the camera. Keep short runs of triangles
//! together so the near end of a sleeve cannot cover the whole viewport.
use super::{pose::Uniforms, Shape};
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::ops::Range;

struct Batch {
    part: usize,
    indices: Range<u32>,
    centre: Vec3,
    radii: Vec3,
}

pub struct Batches(Vec<Batch>);

impl Batches {
    /// Only at upload. Each triangle belongs to exactly one rigid part.
    /// Preserve index order, including glass and decals.
    pub fn new(shape: &Shape) -> Self {
        let mut batches = Vec::new();
        let mut start = 0;
        while start < shape.indices.len() {
            let mut low = Vec3::INFINITY;
            let mut high = Vec3::NEG_INFINITY;
            let vertex = |i: u32| shape.vertices[i as usize];
            let part = vertex(shape.indices[start]).part;
            let mut end = start;
            // Start a new box across a gap or a long run along the barrel.
            let depth = vertex(shape.indices[start]).position[2];
            for triangle in shape.indices[start..].as_chunks::<3>().0.iter().take(192) {
                let first = vertex(triangle[0]);
                if first.part != part || (depth - first.position[2]).abs() > 96. {
                    break;
                }
                for &i in triangle {
                    let v = vertex(i);
                    debug_assert_eq!(part, v.part);
                    let p = Vec3::from(v.position);
                    low = low.min(p);
                    high = high.max(p);
                }
                end += 3;
            }
            batches.push(Batch {
                part: part as usize,
                indices: start as u32..end as u32,
                centre: (low + high) * 0.5,
                radii: (high - low) * 0.5,
            });
            start = end;
        }
        Self(batches)
    }

    /// Issue the visible runs and return the scissor for the focus pass.
    /// A point outside the resolved silhouette has zero alpha. Sight blur
    /// only filters occupied pixels, whereas reload blur filters the world.
    pub fn draw(
        &self,
        data: &Uniforms,
        width: u32,
        height: u32,
        mut issue: impl FnMut(Range<u32>),
    ) -> Option<[u32; 4]> {
        let size = Vec2::new(width as f32, height as f32);
        let zoom = data.inspection[2];
        let origin = 0.5
            * size
            * Vec2::new(
                1. + data.bench[0] + data.inspection[0],
                1. - data.bench[2] - data.inspection[1],
            );
        let pixels = Vec2::new(1., -1.) * (size.y * 0.5 * data.view[1] * zoom);
        let mut min = size;
        let mut max = Vec2::ZERO;
        let mut run: Range<u32> = 0..0;
        for b in &self.0 {
            let m = Mat4::from_cols_array_2d(&data.matrices[b.part]);
            if m.w_axis.w == 0. {
                continue;
            }
            let c = m.transform_point3(b.centre);
            let r = Mat3::from_mat4(m).abs() * b.radii;
            // Project camera-space intervals, clipping z at the same 8 mm
            // as kit(). Both endpoints matter if an axis straddles zero.
            let far = c.z + r.z;
            if far < 8. {
                continue;
            }
            let near = (c.z - r.z).max(8.);
            let p = c.truncate() * pixels;
            let e = r.truncate() * pixels.abs();
            let a = origin + ((p - e) / near).min((p - e) / far) - 1.;
            let z = origin + ((p + e) / near).max((p + e) / far) + 1.;
            if a.cmpge(size).any() || z.cmple(Vec2::ZERO).any() {
                continue;
            }
            min = min.min(a);
            max = max.max(z);
            // A few clipped triangles are cheaper than another Wasm-to-JS
            // call. Split only across a substantial gap in the index buffer.
            if run.is_empty() || b.indices.start - run.end >= 3 * 1024 {
                if !run.is_empty() {
                    issue(run);
                }
                run = b.indices.clone();
            } else {
                run.end = b.indices.end;
            }
        }
        if !run.is_empty() {
            issue(run);
        }
        if data.bench[1] > 0.5 || data.focus[3] * size.y >= 0.5 {
            return Some([0, 0, width, height]);
        }
        let [x, y] = min.max(Vec2::ZERO).floor().as_uvec2().to_array();
        let [x1, y1] = max.min(size).ceil().as_uvec2().to_array();
        (x < x1 && y < y1).then(|| [x, y, x1 - x, y1 - y])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::firearms::{pose::Frame, Detail, Kit};

    #[test]
    fn visible_vertices_survive_culling_and_focus_covers_the_right_pixels() {
        for (slot, parts) in [(2, 0), (3, 2), (4, 0), (4, 1), (5, 0), (8, 0), (9, 0)] {
            let kit = Kit::checked(slot, parts, 281).unwrap();
            let shape = kit.build(Detail::Full);
            let batches = Batches::new(&shape);
            let hip = Frame {
                slot,
                parts,
                raise: 1.,
                shot_age: 2.,
                ..Frame::default()
            };
            for (pose, frame) in [
                hip,
                Frame {
                    ads: 1.,
                    blur: 0.015,
                    ..hip
                },
                Frame {
                    reload: 0.28,
                    ..hip
                },
                Frame {
                    loading: 2,
                    reload: 0.61,
                    ..hip
                },
                Frame {
                    shot_age: 0.011,
                    ..hip
                },
                Frame {
                    shot_age: 0.127,
                    ..hip
                },
                Frame {
                    release: 0.22,
                    ..hip
                },
                Frame {
                    throwable: 1.,
                    ..hip
                },
                Frame { sprint: 1., ..hip },
                Frame {
                    turn: [-61., 27., -14.],
                    shift: [-171., 96., -88.],
                    ..hip
                },
                Frame {
                    preview: true,
                    bench: [0.34, -22., 13.],
                    inspection: [-0.1, 0.05, 2.7],
                    ..hip
                },
                Frame {
                    focus: [0., 0., 0.003],
                    ..hip
                },
            ]
            .into_iter()
            .enumerate()
            {
                for (w, h) in [(1440, 900), (390, 815)] {
                    let u = frame.uniforms(kit, w as f32 / h as f32, [0.; 4]);
                    let mut runs = Vec::new();
                    let rect = batches.draw(&u, w, h, |range| runs.push(range));
                    if frame.preview || frame.focus[2] > 0. {
                        assert_eq!(rect, Some([0, 0, w, h]));
                    }
                    let drawn: usize = runs.iter().map(Range::len).sum();
                    if slot == 4 && parts == 0 && w == 1440 && pose == 0 {
                        let [_, _, dx, dy] = rect.unwrap();
                        assert!(
                            dx * dy < w * h / 2,
                            "{rect:?} {drawn} {}",
                            shape.indices.len()
                        );
                        assert!(drawn < shape.indices.len() * 4 / 5);
                    }
                    let mut kept = vec![false; shape.vertices.len()];
                    for run in runs {
                        for &i in &shape.indices[run.start as usize..run.end as usize] {
                            kept[i as usize] = true;
                        }
                    }
                    for (i, v) in shape.vertices.iter().enumerate() {
                        let m = Mat4::from_cols_array_2d(&u.matrices[v.part as usize]);
                        if m.w_axis.w == 0. {
                            continue;
                        }
                        let p = m.transform_point3(Vec3::from(v.position));
                        if p.z < 8. {
                            continue;
                        }
                        let q = p.truncate() * (u.view[1] * u.inspection[2] / p.z);
                        let x =
                            (q.x / u.view[0] + u.bench[0] + u.inspection[0] + 1.) * 0.5 * w as f32;
                        let y = (1. - q.y - u.bench[2] - u.inspection[1]) * 0.5 * h as f32;
                        if (0.0..w as f32).contains(&x) && (0.0..h as f32).contains(&y) {
                            let [a, b, dx, dy] = rect.unwrap();
                            assert!(
                                kept[i]
                                    && (a..a + dx).contains(&(x as u32))
                                    && (b..b + dy).contains(&(y as u32)),
                                "slot {slot}, part {}, ({x}, {y}) outside {rect:?}",
                                v.part
                            );
                        }
                    }
                }
            }
        }
    }
}
