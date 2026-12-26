//! Representative floors, wall corners and a ramp. No Mob Pit room types.

use distributed_game_three::{Heightfield, Wedge};

/// Floor tile edge, metres.
pub const TILE: f32 = 8.0;
/// Wall height, metres.
pub const WALL_HEIGHT: f32 = 2.4;
/// Wall thickness, metres.
pub const WALL_THICK: f32 = 0.4;

/// Two connected floor tiles. The shared edge is the join a doorway would use.
#[must_use]
pub fn connected_floors() -> [Heightfield; 2] {
    [floor(0.0, 0.0), floor(TILE, 0.0)]
}

/// Outside wall boxes as `(center_x, center_y, size_x, size_y)` on the game floor.
/// Corners sit outside the tiles so neighbouring faces do not overlap.
#[must_use]
pub fn outside_walls() -> Vec<(f32, f32, f32, f32)> {
    let outer = TILE * 2.0;
    let t = WALL_THICK;
    vec![
        (outer * 0.5, -t * 0.5, outer + t * 2.0, t),
        (outer * 0.5, TILE + t * 0.5, outer + t * 2.0, t),
        (-t * 0.5, TILE * 0.5, t, TILE),
        (outer + t * 0.5, TILE * 0.5, t, TILE),
    ]
}

/// Ramp climbing toward +x on the first tile.
#[must_use]
pub fn ramp() -> Wedge {
    Wedge {
        x0: 1.5,
        y0: 3.0,
        x1: 4.5,
        y1: 5.0,
        height: 1.2,
        uphill: 0,
    }
}

fn floor(min_x: f32, min_y: f32) -> Heightfield {
    Heightfield {
        min_x,
        min_y,
        cell: TILE,
        nx: 2,
        ny: 2,
        heights: vec![0.0; 4],
        hole_below: -100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_floors_share_the_join_edge() {
        let [left, right] = connected_floors();
        assert_eq!(left.min_x + TILE, right.min_x);
        assert_eq!(left.min_y, right.min_y);
        assert_eq!(left.mesh().vertex_count(), 4);
        assert_eq!(right.mesh().vertex_count(), 4);
    }

    #[test]
    fn outside_walls_sit_beyond_the_floor_edges() {
        let walls = outside_walls();
        assert_eq!(walls.len(), 4);
        assert!(walls
            .iter()
            .any(|(_, y, _, size_y)| *y < 0.0 && *size_y == WALL_THICK));
        assert!(walls
            .iter()
            .any(|(x, _, size_x, _)| *x < 0.0 && *size_x == WALL_THICK));
    }

    #[test]
    fn ramp_mesh_is_a_closed_wedge() {
        let mesh = ramp().mesh();
        assert_eq!(mesh.vertex_count(), 20);
        assert_eq!(mesh.indices.len(), 30);
    }
}
