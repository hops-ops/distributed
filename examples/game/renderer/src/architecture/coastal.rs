//! The two narrow collision walls bordering a marine room cut read as one
//! sedimentary outcrop. Canonical edge coordinates give both owners the
//! same strata, hue, fracture positions and profile along the shared face.
use super::*;
use game_sim::mobpit::{drainage::survey, ROOM_SIZE};

#[derive(Clone, Copy, Debug, PartialEq)]
struct CoastWall {
    seed: u32,
    biome: u8,
    exposure: f32,
}

fn survey_wall(ctx: &PitRoomContext, piece: &WallPiece) -> Option<CoastWall> {
    let frame = WallFrame::new(piece);
    if frame.length <= 1. {
        return None;
    }
    let along = if frame.along_x { piece.x } else { piece.y } as f32;
    let edge = if frame.along_x { piece.y } else { piece.x };
    let owner = if frame.along_x {
        (ctx.x, ctx.y.wrapping_sub(i32::from(edge < 0.)))
    } else {
        (ctx.x.wrapping_sub(i32::from(edge < 0.)), ctx.y)
    };
    let salt = 7231 + u32::from(frame.along_x) * 2 + u32::from(along > 0.);
    let seed = grid::mix(ctx.seed, salt, owner.0, owner.1);
    let mut exposure = 0.;
    let mut strong = 0;
    // Sample both approaches, not the artificial support beneath the wall.
    // A canonical owner also avoids floating-point drift across signed cuts.
    for dt in [-0.42, -0.21, 0., 0.21, 0.42] {
        let u = along + frame.length * dt;
        for across in [-1.8, 1.8] {
            let (cell, v) = if across > 0. {
                let next = if frame.along_x {
                    (owner.0, owner.1.wrapping_add(1))
                } else {
                    (owner.0.wrapping_add(1), owner.1)
                };
                (next, HALF + across - ROOM_SIZE)
            } else {
                (owner, HALF + across)
            };
            let [x, y] = if frame.along_x { [u, v] } else { [v, u] };
            let sea = survey(ctx.seed, cell, x, y).sea;
            exposure += sea * 0.1;
            strong += usize::from(sea > 0.42);
        }
    }
    // Keep occasional surviving harbor masonry amongst marine outcrops.
    if exposure < 0.25 || strong < 3 || (seed.is_multiple_of(7) && exposure < 0.9) {
        return None;
    }
    Some(CoastWall {
        seed,
        biome: grid::biome(ctx.seed, owner, (grid::CELL * 0.5, grid::CELL * 0.5)),
        exposure,
    })
}

pub(super) fn is_coastal(ctx: &PitRoomContext, piece: &WallPiece) -> bool {
    survey_wall(ctx, piece).is_some()
}

const LEVELS: usize = 10;

struct Section {
    face: [Point; LEVELS],
    ridge: Point,
    seam: Point,
}

impl CoastWall {
    fn rock(self, mesh: &mut Architecture, frame: &WallFrame, seam_sign: f32) {
        let mut rng = Random::new(self.seed ^ 21913);
        let palette = Palette::for_region(region(self.biome));
        let sandstone = rng.sample() > if self.biome == 0 { 0.60 } else { 0.20 };
        let rock = if sandstone {
            blend(palette.rock, [0.88, 0.69, 0.45], 0.75)
        } else {
            blend(palette.rock, [0.53, 0.62, 0.64], 0.71)
        };
        let bed = BASIN.level() - 0.27;
        let phase = rng.range(0., std::f32::consts::TAU);
        let count = (frame.length / rng.range(0.83, 1.36)).ceil() as usize;
        let step = frame.length / count as f32;
        let half = frame.length * 0.5;
        let depth = frame.depth * 0.5;
        let outer = -seam_sign;
        let mut sections = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let end = i == 0 || i == count;
            let x = -half
                + step * i as f32
                + if end {
                    0.
                } else {
                    rng.range(-0.31, 0.31) * step
                };
            let fracture = (x * 0.46 + phase).sin();
            let strata =
                0.105 * (x * 0.36 + phase).sin() + 0.06 * x / half + rng.range(-0.035, 0.035);
            let peak = if end {
                WALL_HEIGHT
            } else {
                // A broad ledge alternates with short fractured ridges.
                // Some of the crests still reach the exact wall height.
                WALL_HEIGHT - (0.05 + 0.17 * fracture.abs()) * rng.range(0.25, 1.)
            };
            let shoulder = if end {
                peak
            } else {
                peak - rng.range(0.045, 0.22)
            };
            let heights = [
                bed,
                -0.51,
                -0.30 + strata * 0.32,
                -0.09 + strata,
                0.18 + strata,
                0.45 + strata * 1.3,
                0.51 + strata * 1.3,
                0.88 + strata,
                (1.17 + strata).min(shoulder - 0.07),
                shoulder,
            ];
            let face = std::array::from_fn(|j| {
                // Slight erosion at the tide and deeper, irregular joints at
                // the soft stratum. The broader ridges stay within 7 cm of
                // the collider, and each end meets the solid pier.
                let cut = if end {
                    0.
                } else {
                    match j {
                        0 | 1 | 4 | 7 => rng.range(0., 0.021),
                        2 | 3 | 6 => rng.range(0.06, 0.11),
                        _ => rng.range(0.008, 0.062),
                    }
                };
                let slip = if end {
                    0.
                } else {
                    rng.range(-0.11, 0.11) * step
                };
                frame.point([x + slip, heights[j], outer * (depth - cut)])
            });
            sections.push(Section {
                face,
                ridge: frame.point([x, peak, 0.]),
                seam: frame.point([x, peak, seam_sign * depth]),
            });
        }
        // A weathered rock surface has bands of different minerals, but the
        // shift in height, depth and color around a joint breaks repetition.
        let salt = blend(rock, [0.94, 0.85, 0.67], 0.33);
        let tidal = blend(tint(rock, 0.54), [0.24, 0.35, 0.29], 0.42);
        let clay = if sandstone {
            blend(rock, [0.44, 0.29, 0.16], 0.46)
        } else {
            blend(rock, [0.29, 0.35, 0.39], 0.55)
        };
        let band = [
            tint(tidal, 0.67),
            tidal,
            tint(tidal, 0.87),
            blend(rock, tidal, 0.24),
            tint(rock, 1.10),
            clay,
            salt,
            rock,
            blend(clay, salt, 0.65),
        ];
        let surface = Surface::Rock;
        for pair in sections.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let weather = rng.range(0.78, 1.14);
            for (j, &pigment) in band.iter().enumerate() {
                let color = tint(pigment, weather * rng.range(0.87, 1.12));
                let mut face = [a.face[j], b.face[j], b.face[j + 1], a.face[j + 1]];
                if outer < 0. {
                    face.reverse();
                }
                // Split uneven sedimentary bedding into individual facets.
                mesh.face_as(&face[..3], color, surface);
                mesh.face_as(
                    &[face[0], face[2], face[3]],
                    tint(color, rng.range(0.87, 1.08)),
                    surface,
                );
            }
            let lichen = blend(rock, palette.moss, rng.range(0.05, 0.35));
            for (mut cap, color) in [
                ([a.seam, b.seam, b.ridge, a.ridge], tint(rock, weather)),
                (
                    [a.ridge, b.ridge, b.face[LEVELS - 1], a.face[LEVELS - 1]],
                    tint(lichen, weather),
                ),
            ] {
                if outer > 0. {
                    cap.reverse();
                }
                mesh.face_as(&cap[..3], color, surface);
                mesh.face_as(&[cap[0], cap[2], cap[3]], tint(color, 0.94), surface);
            }
            // The shared inner face has matching height at every station.
            // Close the strip when its neighbor is outside the render window.
            let seam_base = |p: Point| [p[0], bed, p[2]];
            let mut back = [seam_base(a.seam), seam_base(b.seam), b.seam, a.seam];
            if outer > 0. {
                back.reverse();
            }
            mesh.face_as(&back, tint(rock, 0.72), surface);
        }
        for (i, s) in [sections.first().unwrap(), sections.last().unwrap()]
            .into_iter()
            .enumerate()
        {
            let mut end = [
                s.face[0],
                s.face[LEVELS - 1],
                s.seam,
                [s.seam[0], bed, s.seam[2]],
            ];
            if (i == 0) != (outer > 0.) {
                end.reverse();
            }
            mesh.face_as(&end, rock, surface);
        }
    }
}

/// Preserve the innermost masonry jamb when it carries an arch. The edge
/// owner's two pieces select the same treatment on opposite sides.
pub(super) fn emit(
    ctx: &PitRoomContext,
    piece: &WallPiece,
    mesh: &mut Architecture,
    mut record_finish: impl FnMut(std::ops::Range<usize>, u8),
) -> bool {
    let Some(coast) = survey_wall(ctx, piece) else {
        return false;
    };
    let frame = WallFrame::new(piece);
    let (edge, seam_sign) = if frame.along_x {
        (if piece.y > 0. { 4 } else { 8 }, -(piece.y.signum() as f32))
    } else {
        (if piece.x > 0. { 1 } else { 2 }, piece.x.signum() as f32)
    };
    let along_sign = if frame.along_x {
        piece.x.signum()
    } else {
        piece.y.signum()
    } as f32;
    let jamb = if gateway_site(ctx, edge).is_some() {
        0.92
    } else {
        0.
    };
    if jamb > 0. {
        let jamb_frame = WallFrame {
            origin: frame.point([-along_sign * (frame.length - jamb) * 0.5, 0., 0.]),
            length: jamb,
            ..frame
        };
        let owner = Palette::for_region(region(coast.biome));
        // Keep the trim continuous to the paired gateway.
        let first = mesh.materials.len();
        jamb_frame.wall(mesh, &owner, &mut Random::new(coast.seed ^ 741));
        record_finish(first..mesh.materials.len(), coast.biome);
    }
    let rock_frame = WallFrame {
        origin: frame.point([along_sign * jamb * 0.5, 0., 0.]),
        length: frame.length - jamb,
        ..frame
    };
    coast.rock(mesh, &rock_frame, seam_sign);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    #[test]
    fn marine_variants_are_shared_across_signed_room_edges() {
        let mut coast = 0;
        let mut inland = 0;
        for (x, y) in [
            (10, -7),
            (-22, -7),
            (-6, -6),
            (-14, -4),
            (0, 0),
            (i32::MAX, i32::MIN),
        ] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            for (a, b, horizontal) in [(1, 2, false), (4, 8, true)] {
                let next = PitRoomContext {
                    x: x.wrapping_add(i32::from(!horizontal)),
                    y: y.wrapping_add(i32::from(horizontal)),
                    ..ctx
                };
                for side in [-1., 1.] {
                    let piece = |edge| {
                        wall_pieces(0)
                            .into_iter()
                            .find(|p| {
                                let length = if horizontal { p.width } else { p.depth };
                                let across = if horizontal { p.y } else { p.x };
                                let along = if horizontal { p.x } else { p.y };
                                length > 1.
                                    && across.signum() == (if edge == a { 1. } else { -1. })
                                    && along.signum() == side
                            })
                            .unwrap()
                    };
                    let left = survey_wall(&ctx, &piece(a));
                    let right = survey_wall(&next, &piece(b));
                    assert_eq!(left, right, "{x},{y}");
                    coast += usize::from(left.is_some());
                    inland += usize::from(left.is_none());
                }
            }
        }
        assert!(coast >= 3 && inland >= 3, "{coast} coast, {inland} inland");
    }

    #[test]
    fn rock_geometry_is_bounded_and_shared_ridges_match() {
        for ctx in [
            PitRoomContext {
                seed: DEFAULT_SEED,
                x: -22,
                y: -7,
            },
            PitRoomContext {
                seed: DEFAULT_SEED,
                x: 10,
                y: -7,
            },
        ] {
            for piece in wall_pieces(0).into_iter().filter(|p| is_coastal(&ctx, p)) {
                let frame = WallFrame::new(&piece);
                let coast = survey_wall(&ctx, &piece).unwrap();
                let build = |sign| {
                    let mut mesh = Architecture::default();
                    coast.rock(&mut mesh, &frame, sign);
                    mesh
                };
                let a = build(1.);
                let b = build(-1.);
                assert_eq!(a.positions, build(1.).positions);
                assert!(a.indices.len() <= 2500);
                let points = a.positions.as_chunks::<3>().0;
                for &[i, j, k] in a.indices.as_chunks::<3>().0 {
                    let [u, v, w] = [i, j, k].map(|i| points[i as usize]);
                    let a = add(v, u.map(|n| -n));
                    let b = add(w, u.map(|n| -n));
                    let area = [
                        a[1] * b[2] - a[2] * b[1],
                        a[2] * b[0] - a[0] * b[2],
                        a[0] * b[1] - a[1] * b[0],
                    ]
                    .into_iter()
                    .map(|v| v * v)
                    .sum::<f32>();
                    assert!(area > 1.0e-9);
                }
                let uv = facade_uv(&a);
                let mut beds = 0;
                for &[i, j, k] in a.indices.as_chunks::<3>().0 {
                    let [u, v, w] = [i, j, k].map(|i| points[i as usize]);
                    let d = add(v, u.map(|n| -n));
                    let e = add(w, u.map(|n| -n));
                    let normal = [
                        d[1] * e[2] - d[2] * e[1],
                        d[2] * e[0] - d[0] * e[2],
                        d[0] * e[1] - d[1] * e[0],
                    ]
                    .map(f32::abs);
                    if normal[1] < normal[0].max(normal[2]) {
                        for n in [i, j, k] {
                            let t = n as usize * 2;
                            assert!((uv[t + 1] - uv[t] - points[n as usize][1] / 1.5).abs() < 1e-5);
                        }
                        beds += 1;
                    }
                }
                assert!(beds > 0);
                assert!(a.materials.iter().all(|s| *s == Surface::Rock));
                assert!(a.colors.iter().all(|c| (0.0..=1.0).contains(c)));
                for p in a.positions.as_chunks::<3>().0 {
                    assert!((p[0] - piece.x as f32).abs() <= piece.width as f32 / 2. + 0.001);
                    assert!((p[2] - piece.y as f32).abs() <= piece.depth as f32 / 2. + 0.001);
                    assert!(p[1] <= WALL_HEIGHT + 0.001 && p[1].is_finite());
                }
                let seam = |mesh: &Architecture, sign: f32| {
                    mesh.positions
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .filter_map(|p| {
                            let (u, v) = if frame.along_x {
                                (p[0], p[2] - frame.origin[2])
                            } else {
                                (p[2], frame.origin[0] - p[0])
                            };
                            ((v - sign * frame.depth * 0.5).abs() < 0.001 && p[1] >= 1.3)
                                .then_some([u, p[1]])
                        })
                        .collect::<Vec<_>>()
                };
                assert!(seam(&a, 1.)
                    .iter()
                    .all(|point| seam(&b, -1.).contains(point)));
            }
        }
    }
}
