//! The simulation samples a two-metre passage beyond every room edge.
//! Rendering owns only the room's square: adjacent chunks meet at the
//! same elevation without drawing two coplanar floors.
use game_sim::{
    arena::HALF,
    mobpit::{meadow::vertex_normals, RoomTerrain},
};

pub(crate) struct TerrainMesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

pub(crate) fn visible_terrain(terrain: &RoomTerrain) -> TerrainMesh {
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    let mut mesh = TerrainMesh {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
    };
    if terrain.cell <= 0.0 || nx < 2 || ny < 2 || terrain.heights.len() < nx * ny {
        return mesh;
    }
    // room_terrain's lattice includes both +/- HALF exactly. The extended
    // heights remain available to prediction and to mobs in passages.
    let bounds = |min: f32, count: usize| {
        let sample = |x: f32| {
            ((x - min) / terrain.cell)
                .round()
                .clamp(0.0, (count - 1) as f32) as usize
        };
        (sample(-HALF), sample(HALF))
    };
    let (x0, x1) = bounds(terrain.min_x, nx);
    let (y0, y1) = bounds(terrain.min_y, ny);
    let width = x1 - x0 + 1;
    let vertices = width * (y1 - y0 + 1);
    mesh.positions.reserve_exact(vertices * 3);
    // The apron participates in lighting, then only the visible rectangle
    // needs to cross the GPU boundary. Compact the rows in place.
    let mut normals = vertex_normals(terrain);
    for row in y0..=y1 {
        let start = row * nx + x0;
        normals.copy_within(start..start + width, (row - y0) * width);
    }
    normals.truncate(vertices);
    mesh.normals = normals.into_flattened();
    mesh.uvs.reserve_exact(vertices * 2);
    mesh.indices.reserve_exact((x1 - x0) * (y1 - y0) * 6);
    for row in y0..=y1 {
        for col in x0..=x1 {
            let x = terrain.min_x + col as f32 * terrain.cell;
            let y = terrain.min_y + row as f32 * terrain.cell;
            let height = terrain.heights[row * nx + col];
            mesh.positions
                .extend([x, if height < -100.0 { 0.0 } else { height }, y]);
            mesh.uvs
                .extend([x / (HALF * 2.0) + 0.5, y / (HALF * 2.0) + 0.5]);
            if row == y1 || col == x1 {
                continue;
            }
            let original = row * nx + col;
            if [original, original + 1, original + nx, original + nx + 1]
                .iter()
                .any(|&i| terrain.heights[i] < -100.0)
            {
                continue;
            }
            let a = ((row - y0) * width + col - x0) as u32;
            let w = width as u32;
            // Three's right-handed triangles face up.
            mesh.indices
                .extend([a, a + w + 1, a + 1, a, a + w, a + w + 1]);
        }
    }
    mesh
}

/// Metadata parallel to new vertices in the floor batch. On the upper
/// surface reuse the local soil pigment and the original texture code.
pub(crate) struct RoofVertex {
    pub source: usize,
    pub depth: f32,
    /// The underside includes vertical risers between adjacent ceilings.
    pub sheltered: bool,
}

/// Diffuse light reaching the lower surface through a broken roof.
/// Splat a small radial kernel at the occupied quads once per edit.
pub(crate) fn roof_cover(roofs: &[game_sim::mobpit::earth::Roof]) -> Vec<f32> {
    use game_sim::mobpit::TERRAIN_CELL as C;
    if roofs.is_empty() {
        return Vec::new();
    }
    let side = (2. * HALF / C) as usize + 1;
    let mut cover = vec![0.; side * side];
    let mut previous = None;
    for r in roofs {
        // Count a covered cell once, regardless of how many decks it has.
        if previous == Some(r.post) {
            continue;
        }
        previous = Some(r.post);
        let [i, j] = r.corner.map(|v| ((v + HALF) / C).round() as isize);
        for y in (j - 3).max(0)..=(j + 4).min(side as isize - 1) {
            for x in (i - 3).max(0)..=(i + 4).min(side as isize - 1) {
                let d2 = (x as f32 - i as f32 - 0.5).powi(2) + (y as f32 - j as f32 - 0.5).powi(2);
                cover[x as usize + y as usize * side] +=
                    (-0.32 * d2).exp() * (0.32 / std::f32::consts::PI);
            }
        }
    }
    cover
}

impl TerrainMesh {
    /// Expose only the outside of supported intervals in each cell.
    /// Adjacent cells can differ at either end, including a step on the
    /// ceiling alone. Never submit the two hidden faces between them.
    pub(crate) fn append_roofs(
        &mut self,
        roofs: &[game_sim::mobpit::earth::Roof],
    ) -> Vec<RoofVertex> {
        use game_sim::mobpit::TERRAIN_CELL as C;
        use std::collections::BTreeMap;
        let index = |[x, y]: [f32; 2]| [x, y].map(|v| ((v + HALF) / C).round() as i32);
        let mut lookup = BTreeMap::new();
        for r in roofs {
            lookup
                .entry(index(r.corner))
                .or_insert_with(Vec::new)
                .push(r);
        }
        let width = (HALF * 2. / C) as usize + 1;
        let mut extra = Vec::new();
        for r in roofs {
            let [u, v] = index(r.corner);
            // Retain the neighbour's two-metre apron for occlusion only.
            // Its mesh owns the geometry beyond the shared line.
            if [u, v]
                .into_iter()
                .any(|i| !(0..width as i32 - 1).contains(&i))
            {
                continue;
            }
            let [x, z] = r.corner;
            let (l, h) = (r.base, r.top);
            let mut face = |normal: [f32; 3], corners: [[f32; 3]; 4], sheltered: bool| {
                let first = (self.positions.len() / 3) as u32;
                for p @ [a, height, b] in corners {
                    let [i, j] = index([a, b]);
                    let source = i as usize + j as usize * width;
                    let depth = if normal[1] > 0. {
                        r.depth
                    } else {
                        (r.depth + h - height).max(0.1)
                    };
                    extra.push(RoofVertex {
                        source,
                        depth,
                        sheltered,
                    });
                    self.positions.extend(p);
                    self.normals.extend(normal);
                    self.uvs.extend_from_within(2 * source..2 * source + 2);
                }
                self.indices.extend([0, 1, 2, 0, 2, 3].map(|n| first + n));
            };
            face(
                [0., 1., 0.],
                [[x, h, z], [x, h, z + C], [x + C, h, z + C], [x + C, h, z]],
                false,
            );
            face(
                [0., -1., 0.],
                [[x, l, z], [x + C, l, z], [x + C, l, z + C], [x, l, z + C]],
                true,
            );
            for (du, dv) in [(1, 0), (0, -1), (-1, 0), (0, 1)] {
                let (nx, nz) = (du as f32, dv as f32);
                let a = x + 0.5 * C * (1. + nx - nz);
                let b = z + 0.5 * C * (1. + nz + nx);
                let (c, d) = (a + nz * C, b - nx * C);
                let mut edge = |low: f32, high: f32, sheltered: bool| {
                    if high > low + 0.0001 {
                        face(
                            [nx, 0., nz],
                            [[a, low, b], [c, low, d], [c, high, d], [a, high, b]],
                            sheltered,
                        );
                    }
                };
                let mut ceiling = h;
                if let Some(others) = lookup.get(&[u + du, v + dv]) {
                    for other in others {
                        if other.base >= ceiling || other.top <= l {
                            continue;
                        }
                        edge(l.max(other.top), ceiling, ceiling < h);
                        ceiling = ceiling.min(other.base);
                    }
                }
                edge(l, ceiling, ceiling < h);
            }
        }
        extra
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{meadow::vertex_normal, terrain, PitRoomContext, ROOM_SIZE};

    #[test]
    fn adjoining_roof_cells_only_emit_the_step_and_all_faces_point_out() {
        use game_sim::mobpit::earth::Roof;
        let mut mesh = visible_terrain(&terrain(&PitRoomContext {
            seed: 9,
            x: 4,
            y: 0,
        }));
        let (start, offset) = (mesh.indices.len(), mesh.positions.len() / 3);
        let a = Roof {
            post: 44 * 89 + 44,
            corner: [0., 0.],
            top: 0.,
            base: -0.6,
            depth: 0.,
        };
        let b = Roof {
            post: a.post + 1,
            corner: [0.5, 0.],
            base: -0.4,
            ..a
        };
        let extra = mesh.append_roofs(&[a, b]);
        let shade = roof_cover(&[a, b]);
        assert!(shade[40 * 81 + 41] > shade[40 * 81 + 38] && shade[40 * 81 + 34] == 0.);
        assert_eq!(extra.len(), 11 * 4);
        assert!(extra.iter().all(|v| v.source < offset));
        assert!(extra.iter().any(|v| v.depth == 0.));
        assert!(extra.iter().any(|v| v.depth == 0.6));
        // Only the two ceilings and the step between them are sheltered.
        assert_eq!(extra.iter().filter(|v| v.sheltered).count(), 3 * 4);
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.uvs.len(), (offset + extra.len()) * 2);
        let pos = mesh.positions.as_chunks::<3>().0;
        let normals = mesh.normals.as_chunks::<3>().0;
        let mut inside = 0;
        for tri in mesh.indices[start..].as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| pos[i as usize]);
            let n = normals[tri[0] as usize];
            let s = |p: [f32; 3]| [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
            let ([x, y, z], [u, v, w]) = (s(b), s(c));
            assert!(n[0] * (y * w - z * v) + n[1] * (z * u - x * w) + n[2] * (x * v - y * u) > 0.);
            if [a, b, c].into_iter().all(|p| p[0] == 0.5) {
                assert!([a, b, c].into_iter().all(|p| (-0.6..=-0.4).contains(&p[1])));
                assert!(tri.iter().all(|&i| extra[i as usize - offset].sheltered));
                inside += 1;
            }
        }
        assert_eq!(inside, 2);
    }

    #[test]
    fn the_neighbouring_room_occludes_each_storey_without_sealing_the_tunnel() {
        use game_sim::mobpit::earth::Roof;
        let mut mesh = visible_terrain(&terrain(&PitRoomContext {
            seed: 9,
            x: 4,
            y: 0,
        }));
        let start = mesh.positions.len();
        let bank = Roof {
            post: 44 * 89 + 83,
            corner: [HALF - 0.5, 0.],
            top: 0.,
            base: -7.,
            depth: 0.,
        };
        let deck = |top, base| Roof {
            post: bank.post + 1,
            corner: [HALF, 0.],
            top,
            base,
            depth: -top,
        };
        let high = deck(0., -0.5);
        let stack = [bank, high, deck(-2.5, -3.), deck(-5.5, -6.)];
        assert_eq!(roof_cover(&stack), roof_cover(&[bank, high]));
        let extra = mesh.append_roofs(&stack);
        // The three intervals belong to the other room. Its faces are
        // absent here, and it can occlude only rock, never open space.
        let mut openings = Vec::new();
        for (i, face) in mesh.positions[start..].chunks_exact(12).enumerate() {
            assert!(face.chunks_exact(3).all(|v| v[0] <= HALF));
            if face.chunks_exact(3).all(|v| v[0] == HALF) {
                assert_eq!(mesh.normals[start + i * 12], 1.);
                assert!(extra[4 * i..4 * i + 4].iter().all(|v| v.sheltered));
                openings.push((face[1], face[7]));
            }
        }
        assert_eq!(openings, [(-2.5, -0.5), (-5.5, -3.), (-7., -6.)]);
    }

    #[test]
    fn normals_follow_faces_and_omit_trench_cells() {
        let cell = 0.5;
        let mut field = RoomTerrain {
            min_x: -cell,
            min_y: -cell,
            cell,
            nx: 3,
            ny: 3,
            heights: (0..9)
                .map(|i| (i % 3) as f32 * 0.25 - (i / 3) as f32 * 0.125)
                .collect(),
        };
        let length = (0.5f32 * 0.5 + 1.0 + 0.25 * 0.25).sqrt();
        let expected = [-0.5 / length, 1.0 / length, 0.25 / length];
        for row in 0..3 {
            for col in 0..3 {
                assert_eq!(vertex_normal(&field, row, col), expected);
            }
        }
        // A trench removes a whole quad. Its large negative sentinel must
        // not bend the rim normals or inversely shade the surviving faces.
        field.heights[0] = game_sim::mobpit::TERRAIN_HOLE;
        assert_eq!(vertex_normal(&field, 1, 1), expected);
        assert_eq!(vertex_normal(&field, 0, 0), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn shared_edges_and_four_way_corners_have_the_same_lighting() {
        let mut inclined = false;
        for (x, y) in [(-5, 2), (4, -7), (-1, -1), (-16, -13)] {
            let mut samples = std::collections::BTreeMap::<_, Vec<_>>::new();
            for dy in 0..=1 {
                for dx in 0..=1 {
                    let ground = terrain(&PitRoomContext {
                        seed: 186474221,
                        x: x + dx,
                        y: y + dy,
                    });
                    let mesh = visible_terrain(&ground);
                    assert_eq!(mesh.normals.len(), mesh.positions.len());
                    for (&p, &n) in mesh
                        .positions
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .zip(mesh.normals.as_chunks::<3>().0)
                    {
                        let norm = n.iter().map(|v| v * v).sum::<f32>();
                        assert!((norm - 1.).abs() < 1e-5 && n[1] > 0.);
                        if p[0] * p[0] != HALF * HALF && p[2] * p[2] != HALF * HALF {
                            continue;
                        }
                        let key = [p[0] + dx as f32 * ROOM_SIZE, p[2] + dy as f32 * ROOM_SIZE]
                            .map(|v| (v / ground.cell).round() as i32);
                        samples.entry(key).or_default().push((p[1], n));
                    }
                }
            }
            assert_eq!(samples.values().filter(|v| v.len() == 4).count(), 1);
            for (key, normals) in samples.iter().filter(|(_, v)| v.len() > 1) {
                let (height, normal) = normals[0];
                inclined |= normal[0].abs() + normal[2].abs() > 0.01;
                for &(h, n) in &normals[1..] {
                    assert_eq!(h, height, "room {x},{y} sample {key:?}");
                    assert!(
                        n.iter().zip(normal).all(|(a, b)| (a - b).abs() < 1e-5),
                        "room {x},{y} sample {key:?}: {normal:?} vs {n:?}"
                    );
                }
            }
        }
        assert!(inclined, "check more than flat floors");
    }

    #[test]
    fn neighbouring_floors_share_only_the_boundary_profile() {
        let left = terrain(&PitRoomContext {
            seed: 186474221,
            x: 0,
            y: 0,
        });
        let right = terrain(&PitRoomContext {
            seed: 186474221,
            x: 1,
            y: 0,
        });
        assert!(left.min_x < -HALF, "simulation includes the passage");
        let left = visible_terrain(&left);
        let right = visible_terrain(&right);
        for mesh in [&left, &right] {
            assert!(!mesh.indices.is_empty());
            assert!(mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[0].abs() <= HALF && p[2].abs() <= HALF));
            assert!(mesh.uvs.iter().all(|&uv| (0.0..=1.0).contains(&uv)));
            for tri in mesh.indices.as_chunks::<3>().0.iter() {
                let [a, b, c] =
                    [tri[0], tri[1], tri[2]].map(|i| &mesh.positions[i as usize * 3..][..3]);
                assert!((b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]) > 0.0);
            }
        }
        let edge = |mesh: &TerrainMesh, x: f32| {
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|v| v[0] == x)
                .map(|v| (v[1], v[2]))
                .collect::<Vec<_>>()
        };
        assert_eq!(edge(&left, HALF), edge(&right, -HALF));
        let left_max = left
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let right_min = right
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| p[0] + ROOM_SIZE)
            .fold(f32::INFINITY, f32::min);
        assert_eq!(left_max, right_min);
    }
}
