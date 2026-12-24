//! The simulation samples a two-metre passage beyond every room edge.
//! Rendering owns only the room's square: adjacent chunks meet at the
//! same elevation without drawing two coplanar floors.
use game_sim::{arena::HALF, mobpit::RoomTerrain};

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
    for row in y0..=y1 {
        for col in x0..=x1 {
            let x = terrain.min_x + col as f32 * terrain.cell;
            let y = terrain.min_y + row as f32 * terrain.cell;
            let height = terrain.heights[row * nx + col];
            mesh.positions
                .extend([x, if height < -100.0 { 0.0 } else { height }, y]);
            mesh.normals.extend(vertex_normal(terrain, row, col));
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

// Average the same upward triangle faces on both sides of the room edge.
// Every visible vertex has a sample apron in the authoritative bed. Include
// the apron faces in the normal even though the neighboring room draws them.
// A cut cell contributes no faces, just as in visible_terrain.
pub(crate) fn vertex_normal(terrain: &RoomTerrain, row: usize, col: usize) -> [f32; 3] {
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    let mut normal = [0.0f32; 3];
    for j in row.saturating_sub(1)..=row.min(ny - 2) {
        for i in col.saturating_sub(1)..=col.min(nx - 2) {
            let start = j * nx + i;
            let [a, b, c, d] =
                [start, start + 1, start + nx, start + nx + 1].map(|k| terrain.heights[k]);
            if [a, b, c, d].iter().any(|&h| h < -100.0) {
                continue;
            }
            let corner = (row - j) * 2 + col - i;
            // Same top-left to bottom-right diagonal and winding as the
            // index buffer. Divide each cross product by the common cell
            // spacing, preserving area weights without a redundant factor.
            if corner != 2 {
                normal[0] += a - b;
                normal[1] += terrain.cell;
                normal[2] += b - d;
            }
            if corner != 1 {
                normal[0] += c - d;
                normal[1] += terrain.cell;
                normal[2] += a - c;
            }
        }
    }
    let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
    if length > 0.0 {
        normal.map(|v| v / length)
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{terrain, PitRoomContext, ROOM_SIZE};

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
