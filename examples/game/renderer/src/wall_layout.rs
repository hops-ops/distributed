//! Visible wall footprints across a continuous room grid. Four different rooms
//! meet at each corner. Their posts own the four squares around that corner,
//! so perpendicular wall segments must end at the posts' inner edges.
use game_sim::{
    arena::HALF,
    mobpit::{DOOR_HALF, WALL_THICKNESS},
};

pub(crate) struct WallPiece {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub depth: f64,
}

pub(crate) fn wall_pieces(open: u8) -> Vec<WallPiece> {
    let thickness = WALL_THICKNESS as f64;
    let segment = (HALF - DOOR_HALF) as f64 - thickness;
    let off = DOOR_HALF as f64 + segment / 2.0;
    let out = HALF as f64 + thickness / 2.0;
    let mut pieces = Vec::with_capacity(12);
    for side in [-1.0, 1.0] {
        let open_h = open & (if side > 0.0 { 4 } else { 8 }) != 0;
        let open_v = open & (if side > 0.0 { 1 } else { 2 }) != 0;
        for along in [-1.0, 1.0] {
            if !open_h {
                pieces.push(WallPiece {
                    x: along * off,
                    y: side * out,
                    width: segment,
                    depth: thickness,
                });
            }
            if !open_v {
                pieces.push(WallPiece {
                    x: side * out,
                    y: along * off,
                    width: thickness,
                    depth: segment,
                });
            }
            pieces.push(WallPiece {
                x: side * out,
                y: along * out,
                width: thickness,
                depth: thickness,
            });
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::ROOM_SIZE;

    #[test]
    fn neighbouring_wall_and_post_faces_have_disjoint_interiors() {
        let pieces: Vec<_> = (0..2)
            .flat_map(|rx| {
                (0..2).flat_map(move |ry| {
                    wall_pieces(0).into_iter().map(move |mut p| {
                        p.x += rx as f64 * ROOM_SIZE as f64;
                        p.y += ry as f64 * ROOM_SIZE as f64;
                        p
                    })
                })
            })
            .collect();
        for (i, a) in pieces.iter().enumerate() {
            for b in &pieces[i + 1..] {
                let x = (a.width + b.width) / 2.0 - (a.x - b.x).abs();
                let y = (a.depth + b.depth) / 2.0 - (a.y - b.y).abs();
                assert!(
                    x <= 1e-8 || y <= 1e-8,
                    "overlapping wall faces at {},{} and {},{}",
                    a.x,
                    a.y,
                    b.x,
                    b.y
                );
            }
        }
        // Each quadrant of the central four-room junction is backed by
        // exactly one post, including when both sides of a room are open.
        for dx in [-1.0, 1.0] {
            for dy in [-1.0, 1.0] {
                let x = HALF as f64 + dx * WALL_THICKNESS as f64 / 2.0;
                let y = HALF as f64 + dy * WALL_THICKNESS as f64 / 2.0;
                assert_eq!(
                    pieces
                        .iter()
                        .filter(
                            |p| (p.x - x).abs() < p.width / 2.0 && (p.y - y).abs() < p.depth / 2.0
                        )
                        .count(),
                    1
                );
            }
        }
        assert_eq!(wall_pieces(15).len(), 4);
    }
}
