//! Hand-set surfaces for the shared settlement road survey.
use super::*;
use game_sim::mobpit::roads::{tile_center, TILE, TILES};

mod paving;
pub(crate) use game_sim::mobpit::roads::RoadNetwork;
pub(super) use paving::{flags, Outline};
pub(crate) use paving::{Dressing, Footings};

pub(super) fn pave(
    plan: &SettlementPlan,
    mesh: &mut Architecture,
    terrain: &RoomTerrain,
    palette: &Palette,
    seed: u32,
) -> Dressing {
    paving::emit(&plan.roads, mesh, terrain, palette, seed)
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, Obstacle, Ramp, DEFAULT_SEED};

    fn layout() -> PitRoomLayout {
        let mut layout = pit_room(&PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        });
        layout.obstacles.clear();
        layout.ramps.clear();
        layout.platforms.clear();
        layout.holes.clear();
        layout
    }

    fn ground(height: impl Fn(f32, f32) -> f32) -> RoomTerrain {
        let n = (TILES + 9) as u16;
        let heights = (0..usize::from(n) * usize::from(n))
            .map(|i| {
                height(
                    -HALF - 2. + (i % usize::from(n)) as f32 * TILE,
                    -HALF - 2. + (i / usize::from(n)) as f32 * TILE,
                )
            })
            .collect();
        RoomTerrain {
            min_x: -HALF - 2.,
            min_y: -HALF - 2.,
            cell: TILE,
            nx: n,
            ny: n,
            heights,
        }
    }

    #[test]
    fn a_crater_breaks_the_road_without_rerouting_the_approaches() {
        use game_sim::mobpit::{living::Sites, RoomMovement};
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 4,
            y: 0,
        };
        let mut room = RoomMovement::new(ctx);
        let layout = pit_room(&ctx);
        let ground = room.terrain();
        let sites = Sites::new(&ctx, &layout, &ground);
        let plan = settlement_plan(&ctx, &layout, &ground, &sites, false);
        let mut mesh = Architecture::default();
        let mut footings = pave(
            &plan,
            &mut mesh,
            &ground,
            &Palette::for_region(Region::Meadow),
            9,
        )
        .footings;
        let [x, y] = [-0.5, 4.5];
        let point = |&i: &u32| {
            let i = i as usize * 3;
            [mesh.positions[i], mesh.positions[i + 2]]
        };
        let near = |p: [f32; 2]| distance(p, [x, y]) < 1.3;
        assert!(mesh.indices.iter().map(point).any(near));
        assert!(room.excavate([x, y, ground.surface(x, y).unwrap().0]));
        let lost = footings.lost_ranges(room.cuts()).unwrap();
        let mut retained = mesh.indices.clone();
        for &[a, b] in lost.as_chunks::<2>().0.iter().rev() {
            retained.drain(a as usize..b as usize);
        }
        assert!(footings
            .lost_ranges(&Default::default())
            .unwrap()
            .is_empty());
        let after = footings.recut(&mesh.indices, room.cuts()).unwrap();
        assert_eq!(retained, after);
        let bed = room.terrain();
        let rubble = scree::fragments(&ctx, layout.biome, &bed, room.cuts(), &footings);
        assert!(rubble.materials.contains(&Surface::Rock));
        assert!(rubble.materials.contains(&Surface::Paving));
        // The centre of every fracture sits in the new road, even on the
        // downhill side. Each piece has a low rim and two bevel rings.
        let mut shards = Architecture::default();
        let palette = Palette::for_region(Region::Meadow);
        footings.shards(&mut shards, &bed, &palette, 9);
        assert!(!shards.indices.is_empty());
        // Five edges, with two quads and a cap vertex per edge.
        let (pieces, tail) = shards
            .positions
            .as_chunks::<3>()
            .0
            .as_chunks::<{ 5 * (4 + 4 + 1) }>();
        assert!(tail.is_empty());
        for shard in pieces {
            let elevations: Vec<_> = shard
                .iter()
                .map(|&[x, h, y]| h - bed.surface(x, y).unwrap().0)
                .collect();
            assert!(elevations.iter().any(|&d| d < 0.));
            assert!(elevations.iter().any(|&d| d > 0.));
        }
        assert!(!after.iter().map(point).any(near));
        let far = |indices: &[u32]| {
            indices
                .iter()
                .copied()
                .filter(|i| {
                    let [x, z] = point(i);
                    x.abs().max(z.abs()) > 16.
                })
                .collect::<Vec<_>>()
        };
        assert!(!far(&after).is_empty());
        assert_eq!(far(&mesh.indices), far(&after));
        assert!(footings.recut(&after, room.cuts()).is_none());
        assert_eq!(
            footings.recut(&after, &Default::default()).unwrap(),
            mesh.indices
        );
        let mut repaired = Architecture::default();
        footings.shards(&mut repaired, &ground, &palette, 9);
        assert!(repaired.indices.is_empty());
    }

    #[test]
    fn paths_exclude_spring_ledge_collision_shapes() {
        let field = ground(|_, _| 0.3);
        let ledges = [([0., 0.], 2.2, 2.8), ([3.7, 3.], 1.1, 2.0)];
        let road = RoadNetwork::plan(&layout(), &field, &[], None, None, None, ledges);
        let mut mesh = Architecture::default();
        paving::emit(
            &road,
            &mut mesh,
            &field,
            &Palette::for_region(Region::Meadow),
            9,
        );
        assert!(!mesh.indices.is_empty());
        for &[x, _, z] in mesh.positions.as_chunks::<3>().0 {
            assert!(ledges
                .iter()
                .all(|&(center, radius, _)| distance([x, z], center) >= radius));
        }
    }

    #[test]
    fn surveyed_roads_connect_gate_lanes_and_avoid_reserved_ground() {
        let mut layout = layout();
        layout.obstacles.push(Obstacle {
            x: 5.,
            y: -4.,
            r: 1.4,
            look: 0,
        });
        layout.ramps.push(Ramp {
            x0: -7.,
            x1: -4.,
            y0: -1.5,
            y1: 1.5,
            height: 1.5,
            uphill: 0,
            degrees: 26,
        });
        let field = ground(|x, z| 1. + x * 0.025 - z * 0.01);
        let garden = ([-2., 6.], [2., 9.]);
        let road = RoadNetwork::plan(
            &layout,
            &field,
            &[Recipe::House],
            Some(garden),
            None,
            None,
            std::iter::empty(),
        );
        for point in [[-19.75, 0.25], [19.75, 0.25], [0.25, -19.75], [0.25, 19.75]] {
            assert!(road.covers(point), "missing gate approach at {point:?}");
        }
        assert!(road.approaches()[0].is_some());
        let mut mesh = Architecture::default();
        paving::emit(
            &road,
            &mut mesh,
            &field,
            &Palette::for_region(Region::Meadow),
            78,
        );
        assert!(!mesh.indices.is_empty());
        for &[x, y, z] in mesh.positions.as_chunks::<3>().0 {
            let rise = y - field.surface(x, z).unwrap().0;
            assert!(
                (rise + 0.010).abs() < 1e-4 || (0.020..=0.10).contains(&rise),
                "only the foot should be embedded, got {rise}"
            );
            assert!(distance([x, z], [5., -4.]) >= 1.4);
            assert!(!((-7. ..=-4.).contains(&x) && (-1.5..=1.5).contains(&z)));
            assert!(
                !(x >= garden.0[0] && x <= garden.1[0] && z >= garden.0[1] && z <= garden.1[1])
            );
        }
        // Another owner with a different room layout retains the same
        // central gate pavement pattern on its shared terrain edge.
        let other = RoadNetwork::plan(
            &super::tests::layout(),
            &field,
            &[],
            None,
            None,
            None,
            std::iter::empty(),
        );
        for i in 0..TILES {
            let z = -HALF + (i as f32 + 0.5) * TILE;
            assert_eq!(road.covers([19.75, z]), other.covers([-19.75, z]));
        }
    }

    #[test]
    fn paving_stops_at_water_and_leaves_independent_bank_approaches() {
        let field = ground(|x, _| if x.abs() < 1.8 { -1.1 } else { 0.1 });
        let road = RoadNetwork::for_room(&layout(), &field, &[], &Default::default());
        assert!(road.covers([-19.75, 0.25]));
        assert!(road.covers([19.75, 0.25]));
        let mut mesh = Architecture::default();
        paving::emit(
            &road,
            &mut mesh,
            &field,
            &Palette::for_region(Region::Meadow),
            11,
        );
        assert!(!mesh.positions.is_empty());
        assert!(mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| p[1] >= BASIN.level() + 0.025));
    }

    fn irregular_paving_fixture() -> (Vec<u8>, RoomTerrain) {
        let mut tiles = vec![0; TILES * TILES];
        for row in 37..43 {
            for col in 34..46 {
                if (col, row) != (40, 39) {
                    tiles[row * TILES + col] = 2;
                }
            }
        }
        (tiles, ground(|_, _| 0.))
    }

    fn dress_paving(tiles: &[u8], field: &RoomTerrain, seed: u32) -> (Architecture, Vec<[f32; 2]>) {
        let mut mesh = Architecture::default();
        let dressing = paving::emit_tiles(
            tiles,
            [0.; 2],
            &mut mesh,
            field,
            &Palette::for_region(Region::Meadow),
            seed,
        );
        let mut uv = vec![f32::NAN; mesh.materials.len() * 2];
        dressing.project(&mut uv);
        (mesh, uv.as_chunks::<2>().0.to_vec())
    }

    #[test]
    fn paving_preserves_the_surveyed_footprint_and_a_bounded_mesh() {
        let (tiles, field) = irregular_paving_fixture();
        let hole = tile_center(39 * TILES + 40);
        let low = tile_center(37 * TILES + 34).map(|v| v - TILE * 0.5);
        let high = tile_center(42 * TILES + 45).map(|v| v + TILE * 0.5);
        let occupied = tiles.iter().filter(|&&tile| tile != 0).count();

        for seed in [21, 42, 137] {
            let (mesh, uv) = dress_paving(&tiles, &field, seed);
            let positions = mesh.positions.as_chunks::<3>().0;
            let triangles = mesh.indices.as_chunks::<3>().0;
            assert!(positions.iter().flatten().all(|v| v.is_finite()));
            assert!(uv.iter().flatten().all(|v| v.is_finite()));
            assert!(
                triangles.len() <= occupied * 36,
                "seed {seed}: too many triangles"
            );
            let mut crown_area = 0.;
            assert!(uv.iter().all(|v| (0.0..=1.0).contains(&v[0])));
            // Every triangle is part of a stone. An exposed backing quad would
            // cover the sand at a bank and the live soil further inland.

            for &triangle in triangles {
                let indices = triangle.map(|i| i as usize);
                let [a, b, c] = indices.map(|i| positions[i]);
                let winding = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
                assert!(
                    winding > 0.,
                    "seed {seed}: inverted or empty triangle {triangle:?}"
                );
                let triangle = [a, b, c].map(|[x, _, z]| [x, z]);
                for [x, z] in triangle {
                    assert!((low[0] - 1e-5..=high[0] + 1e-5).contains(&x));
                    assert!((low[1] - 1e-5..=high[1] + 1e-5).contains(&z));
                }

                // Separating axes detect overlap with the entire missing tile,
                // including triangles whose centroids lie outside it.
                let separated = |[x, z]: [f32; 2]| {
                    let radius = (x.abs() + z.abs()) * (TILE * 0.5 - 1e-5);
                    let project = |p: [f32; 2]| (p[0] - hole[0]) * x + (p[1] - hole[1]) * z;
                    triangle.iter().all(|&p| project(p) >= radius)
                        || triangle.iter().all(|&p| project(p) <= -radius)
                };
                assert!(
                    separated([1., 0.])
                        || separated([0., 1.])
                        || (0..3).any(|i| {
                            let [x, z] = triangle[i];
                            let [u, v] = triangle[(i + 1) % 3];
                            separated([z - v, u - x])
                        }),
                    "seed {seed}: paving entered the excluded tile"
                );

                let center = [(a[0] + b[0] + c[0]) / 3., (a[2] + b[2] + c[2]) / 3.];
                let [col, row] = center.map(|v| ((v + HALF) / TILE) as usize);
                assert_ne!(tiles[row * TILES + col], 0);
                if uv[indices[0]][0] == 0. {
                    assert!(indices.iter().all(|&i| positions[i][1] > 0.020));
                    crown_area += winding * 0.5;
                } else {
                    assert!(indices.iter().any(|&i| positions[i][1] < 0.0));
                    assert!(indices.iter().any(|&i| positions[i][1] > 0.020));
                }
            }
            let cover = crown_area / (occupied as f32 * TILE * TILE);
            assert!(
                (0.72..0.95).contains(&cover),
                "irregular fitted stones, got {cover}"
            );
        }
    }

    #[test]
    fn paving_projects_each_slab_and_varies_the_seeded_silhouettes() {
        let (tiles, field) = irregular_paving_fixture();
        let (mesh, uv) = dress_paving(&tiles, &field, 21);
        let (repeat, repeat_uv) = dress_paving(&tiles, &field, 21);
        assert_eq!(mesh.positions, repeat.positions);
        assert_eq!(mesh.indices, repeat.indices);
        assert_eq!(mesh.colors, repeat.colors);
        assert_eq!(uv, repeat_uv);

        let mut profiles = Vec::new();
        for (mesh, uv) in [(mesh, uv), dress_paving(&tiles, &field, 42)] {
            let positions = mesh.positions.as_chunks::<3>().0;
            let starts: Vec<_> = uv
                .iter()
                .enumerate()
                .filter_map(|(i, &[edge, _])| (edge == 0.).then_some(i))
                .collect();
            assert!(starts.len() > 20);
            assert_eq!(starts[0], 0);
            let mut wedges = vec![Vec::<[[f32; 2]; 2]>::new(); starts.len()];
            for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [a, b, c].map(|i| i as usize);
                let slab = starts.partition_point(|&start| start <= a) - 1;
                let start = starts[slab];
                let end = starts.get(slab + 1).copied().unwrap_or(uv.len());
                assert!((start..end).contains(&b) && (start..end).contains(&c));
                assert_eq!(uv[b][0], 1.);
                assert_eq!(uv[c][0], 1.);
                if a == start {
                    wedges[slab].push([b, c].map(|i| [positions[i][0], positions[i][2]]));
                }
            }

            let mut angles = [0_u32; 12];
            let mut spans = (f32::INFINITY, 0_f32);
            let mut elongated = [false; 2];
            let mut broken = 0;
            for (slab, (&start, edges)) in starts.iter().zip(wedges).enumerate() {
                let end = starts.get(slab + 1).copied().unwrap_or(uv.len());
                let salt = uv[start][1].floor();
                assert!((0. ..64.).contains(&salt));
                assert!(uv[start + 1..end].iter().all(|p| p[0] == 1.));
                for (at, uv) in positions[start..end].iter().zip(&uv[start..end]) {
                    let rise = at[1] - field.surface(at[0], at[2]).unwrap().0;
                    assert!((uv[1] - salt - 0.1 - 8. * rise).abs() < 1e-3);
                }
                assert!(edges.len() >= 3, "apex {start} is missing its crown fan");
                let mut min = [f32::INFINITY; 2];
                let mut max = [f32::NEG_INFINITY; 2];
                let mut oblique = 0;
                for [[x, z], [u, v]] in edges {
                    for (axis, [a, b]) in [[x, u], [z, v]].into_iter().enumerate() {
                        min[axis] = min[axis].min(a).min(b);
                        max[axis] = max[axis].max(a).max(b);
                    }
                    let [dx, dz] = [u - x, v - z];
                    let angle = dz.atan2(dx).rem_euclid(std::f32::consts::PI);
                    let bin = ((angle * 12. / std::f32::consts::PI) as usize).min(11);
                    angles[bin] += 1;
                    oblique += usize::from(dx.abs().min(dz.abs()) > 0.04);
                }
                let [width, length] = [max[0] - min[0], max[1] - min[1]];
                let span = width.max(length);
                spans = (spans.0.min(span), spans.1.max(span));
                elongated[0] |= width > 1.25 * length;
                elongated[1] |= length > 1.25 * width;
                broken += usize::from(oblique >= 2);
            }
            assert!(spans.1 > 0.60 && spans.0 < spans.1 * 0.66);
            assert_eq!(elongated, [true, true]);
            assert!(broken > starts.len() / 3, "too many grid-aligned crowns");
            profiles.push(angles);
        }
        let [a, b] = [profiles[0], profiles[1]];
        let [total_a, total_b] = [a.iter().sum::<u32>(), b.iter().sum::<u32>()];
        assert!(
            a.into_iter()
                .zip(b)
                .any(|(a, b)| a * total_b != b * total_a),
            "changing the seed did not change the distribution of edge directions"
        );
    }

    #[test]
    fn stone_shoulders_and_crown_follow_a_sharp_terrain_fold() {
        let mut tiles = vec![0; TILES * TILES];
        tiles[(TILES / 2) * (TILES + 1)] = 2;
        let field = ground(|x, z| if x >= 0.5 && z >= 0.5 { 0.27 } else { 0. });
        let palette = Palette::for_region(Region::Meadow);
        for seed in 0..64 {
            let mut mesh = Architecture::default();
            let dressing = paving::emit_tiles(&tiles, [0.; 2], &mut mesh, &field, &palette, seed);
            let mut uv = vec![0.; mesh.materials.len() * 2];
            dressing.project(&mut uv);
            let positions = mesh.positions.as_chunks::<3>().0;
            for &triangle in mesh.indices.as_chunks::<3>().0 {
                let points = triangle.map(|v| positions[v as usize]);
                let [a, b, c] = points;
                let winding = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
                assert!(winding > 0., "a folded tile must keep a positive winding");
                let [x, y, z] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.);
                let relief = y - field.surface(x, z).unwrap().0;
                let minimum = if uv[triangle[0] as usize * 2] == 0. {
                    0.020
                } else {
                    -0.0101
                };
                assert!((minimum..0.10).contains(&relief), "invalid relief {relief}");
            }
        }
    }

    #[test]
    fn paving_tags_inlays_without_covering_the_ground() {
        let mut tiles = vec![0; TILES * TILES];
        let tile = (TILES / 2) * (TILES + 1) + 2;
        tiles[tile] = 3;
        let field = ground(|_, _| 0.);
        let mut mesh = Architecture::default();
        paving::emit_tiles(
            &tiles,
            [0.; 2],
            &mut mesh,
            &field,
            &Palette::for_region(Region::Meadow),
            21,
        );
        let tags = super::super::finish_codes(&mesh, 3, &[]);
        let paving_flag = super::super::PAVEMENT;
        let positions = mesh.positions.as_chunks::<3>().0;
        assert!(positions.iter().any(|p| p[1] > 0.05));
        assert!(mesh.materials.contains(&Surface::PavingInlay));
        assert!(mesh.materials.iter().all(|&s| s == Surface::PavingInlay));
        assert!(tags.iter().all(|&tag| tag == paving_flag | 6));
    }
}
