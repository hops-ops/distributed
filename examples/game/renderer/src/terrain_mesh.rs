//! The simulation samples a two-metre passage beyond every room edge.
//! Rendering owns only the room's square: adjacent chunks meet at the
//! same flat boundary without drawing two coplanar floors.
use game_sim::{arena::HALF, mobpit::RoomTerrain};

pub(crate) struct TerrainMesh {
    pub positions: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

pub(crate) fn visible_terrain(terrain: &RoomTerrain) -> TerrainMesh {
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    let mut mesh = TerrainMesh {
        positions: Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{terrain, PitRoomContext, ROOM_SIZE};

    #[test]
    fn neighbouring_floors_share_only_the_flat_boundary() {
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
        assert!(left
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p[0] == HALF)
            .all(|p| p[1] == 0.0));
        assert!(right
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| p[0] == -HALF)
            .all(|p| p[1] == 0.0));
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
