//! Walls of field stones, laid without mortar and closed with a row of slabs.
use super::boundary::Span;
use super::*;

/// How far a stone may stand back behind the face of the wall, and the space
/// left around it.
const DEEP: f32 = 0.065;
const GAP: f32 = 0.007;
const COPING: f32 = 0.15;

/// Rounded lump through rings of as many points each, closed over the last
/// one. Its faces share their corners.
fn lump(mesh: &mut Architecture, rings: &mut [Vec<Point>], color: Color) {
    let middle = |ring: &[Point]| {
        let sum = ring.iter().fold([0.; 3], |sum, &p| add(sum, p));
        sum.map(|v| v / ring.len() as f32)
    };
    let less = |a: Point, b: Point| add(a, b.map(|v| -v));
    let tip = middle(rings.last().unwrap());
    let foot = middle(&rings[0]);
    let turn = (0..rings[0].len()).fold([0.; 3], |sum, i| {
        let [x, y, z] = less(rings[0][i], foot);
        let [u, v, w] = less(rings[0][(i + 1) % rings[0].len()], foot);
        add(sum, [y * w - z * v, z * u - x * w, x * v - y * u])
    });
    let ahead = less(tip, foot);
    if (0..3).map(|k| turn[k] * ahead[k]).sum::<f32>() < 0. {
        rings.iter_mut().for_each(|ring| ring.reverse());
    }
    let first = (mesh.positions.len() / 3) as u32;
    let count = rings[0].len() as u32;
    for &p in rings.iter().flatten().chain([&tip]) {
        mesh.positions.extend(p);
        mesh.colors.extend(color);
        mesh.materials.push(Surface::Masonry);
    }
    let last = rings.len() as u32 - 1;
    for i in 0..count {
        let j = (i + 1) % count;
        for ring in 0..last {
            let at = |ring: u32, i: u32| first + ring * count + i;
            let [a, b, c, d] = [at(ring, i), at(ring, j), at(ring + 1, j), at(ring + 1, i)];
            mesh.indices.extend([a, b, c, a, c, d]);
        }
        let top = first + last * count;
        mesh.indices.extend([top + count, top + i, top + j]);
    }
}

/// Cuts a length into pieces of about `size`, each up to a third off.
fn cuts(length: f32, size: f32, rng: &mut Random) -> Vec<f32> {
    let count = (length / size).round().max(1.);
    (0..=count as usize)
        .map(|i| {
            let end = i == 0 || i == count as usize;
            let off = if end { 0. } else { rng.range(-0.3, 0.3) };
            length * ((i as f32 + off) / count - 0.5)
        })
        .collect()
}

impl Span {
    /// Both rooms lay their half of the wall. The slabs on top run through.
    pub(super) fn drystone(self, mesh: &mut Architecture, frame: &WallFrame, seam_sign: f32) {
        let palette = Palette::for_region(region(self.biome));
        let rng = &mut Random::new(self.seed ^ 60_317);
        let paint = |rng: &mut Random| {
            let earth = blend(palette.stone, [0.58, 0.47, 0.36], rng.range(0., 0.45));
            tint(earth, rng.range(0.72, 1.16))
        };
        let outer = -seam_sign;
        let half = frame.depth * 0.5;
        let foot = BASIN.level() - 0.27;
        let top = WALL_HEIGHT - COPING;
        frame.block(
            mesh,
            [0., foot, seam_sign * DEEP * 0.5],
            [frame.length, top - 0.04 - foot, frame.depth - DEEP],
            tint(palette.stone, 0.26),
            0.01,
        );
        // Beds wander, and stones of both sides follow them.
        let mut beds = vec![foot, -0.2];
        while top - beds[beds.len() - 1] > 0.40 {
            beds.push(beds[beds.len() - 1] + rng.range(0.13, 0.31));
        }
        let rest = (top + beds[beds.len() - 1]) * 0.5;
        beds.extend([rest, top]);
        let sway: Vec<f32> = beds.iter().map(|_| rng.range(0., 40.)).collect();
        let bed = |k: usize, x: f32| {
            let level = k < 2 || k + 1 == beds.len();
            let off = (x * 1.9 + sway[k]).sin() + 0.7 * (x * 4.7 + 2. * sway[k]).sin();
            beds[k] + if level { 0. } else { 0.024 * off }
        };
        for k in 0..beds.len() - 1 {
            let high = beds[k + 1] - beds[k];
            let ends = cuts(frame.length, high * rng.range(2.4, 3.3), rng);
            let lean: Vec<f32> = ends
                .iter()
                .map(|x| {
                    let end = x.abs() > frame.length * 0.499;
                    if end {
                        0.
                    } else {
                        rng.range(-0.05, 0.05)
                    }
                })
                .collect();
            for i in 0..ends.len() - 1 {
                let corner = |i: usize, up: usize| {
                    let x = ends[i] + lean[i] * (2. * up as f32 - 1.);
                    [x, bed(k + up, x)]
                };
                let corners = [
                    corner(i, 0),
                    corner(i + 1, 0),
                    corner(i + 1, 1),
                    corner(i, 1),
                ];
                // Every corner has broken off, some of them widely.
                let mut outline = Vec::with_capacity(8);
                for c in 0..4 {
                    let here = corners[c];
                    for next in [corners[(c + 3) % 4], corners[(c + 1) % 4]] {
                        let way = [next[0] - here[0], next[1] - here[1]];
                        let cut = rng.range(0.08, 0.62) * high;
                        let t = (cut / way[0].hypot(way[1])).min(0.42);
                        outline.push([here[0] + t * way[0], here[1] + t * way[1]]);
                    }
                }
                let middle = [0, 1].map(|a| outline.iter().map(|p| p[a]).sum::<f32>() / 8.);
                let out = rng.range(0.004, 0.028);
                let slant = [rng.range(-0.05, 0.05), rng.range(-0.05, 0.05)];
                let mut ring = |inset: f32, back: f32| -> Vec<Point> {
                    outline
                        .iter()
                        .map(|p| {
                            let way = [p[0] - middle[0], p[1] - middle[1]];
                            let far = way[0].hypot(way[1]);
                            let part = (1. - (inset + GAP) / far).max(0.2);
                            let way = way.map(|v| v * part);
                            let tilt = slant[0] * way[0] + slant[1] * way[1];
                            let back = if back < DEEP {
                                (back + tilt + rng.range(-0.006, 0.006)).clamp(0.002, DEEP)
                            } else {
                                back
                            };
                            frame.point([
                                middle[0] + way[0],
                                middle[1] + way[1],
                                outer * (half - back),
                            ])
                        })
                        .collect()
                };
                let mut rings = [ring(0., DEEP), ring(0.034, out)];
                lump(mesh, &mut rings, paint(rng));
            }
        }
        let ends = cuts(frame.length, 0.62, rng);
        for pair in ends.windows(2) {
            let [a, b] = [pair[0] + GAP * 0.5, pair[1] - GAP * 0.5];
            let high = WALL_HEIGHT - rng.range(0., 0.035);
            let [k, l] = [rng.range(0.01, 0.05), rng.range(0.01, 0.05)];
            let back = rng.range(0., 0.02);
            let color = paint(rng);
            let ring = |inset: f32, y: f32| -> Vec<Point> {
                let [a, b] = [a + inset, b - inset];
                let face = half - back - inset;
                [
                    [a, y, -outer * half],
                    [a, y, outer * (face - k)],
                    [a + k, y, outer * face],
                    [b - l, y, outer * face],
                    [b, y, outer * (face - l)],
                    [b, y, -outer * half],
                ]
                .map(|p| frame.point(p))
                .into()
            };
            let mut rings = [
                ring(0.004, top - 0.02),
                ring(0., high - 0.026),
                ring(0.022, high),
            ];
            lump(mesh, &mut rings, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    #[test]
    fn field_stones_stay_inside_the_wall_and_the_slabs_run_through() {
        let mut walls = 0;
        for x in -4..4 {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y: 0,
            };
            for piece in wall_pieces(0) {
                let Some(span) = boundary::span(&ctx, &piece) else {
                    continue;
                };
                walls += 1;
                let frame = WallFrame::new(&piece);
                let build = |sign| {
                    let mut mesh = Architecture::default();
                    span.drystone(&mut mesh, &frame, sign);
                    mesh
                };
                let (a, b) = (build(1.), build(-1.));
                assert!(a.indices.len() < 40_000, "{}", a.indices.len());
                assert!(a.colors.iter().all(|c| (0.0..=1.0).contains(c)));
                for p in a.positions.as_chunks::<3>().0 {
                    assert!((p[0] - piece.x as f32).abs() <= piece.width as f32 / 2. + 0.001);
                    assert!((p[2] - piece.y as f32).abs() <= piece.depth as f32 / 2. + 0.001);
                    assert!(p[1] <= WALL_HEIGHT + 0.001);
                }
                let seam = |mesh: &Architecture, sign: f32| -> Vec<Point> {
                    let on = |p: &&Point| {
                        let v = if frame.along_x {
                            p[2] - frame.origin[2]
                        } else {
                            frame.origin[0] - p[0]
                        };
                        (v - sign * frame.depth * 0.5).abs() < 0.001 && p[1] > 1.4
                    };
                    let points = mesh.positions.as_chunks::<3>().0.iter().filter(on);
                    points
                        .map(|p| [p[1], if frame.along_x { p[0] } else { p[2] }, 0.])
                        .collect()
                };
                let (a, b) = (seam(&a, 1.), seam(&b, -1.));
                assert!(!a.is_empty() && a.iter().all(|p| b.contains(p)));
            }
        }
        assert!(walls > 20);
    }
}
