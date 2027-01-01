//! How the normals of a surface turn when its shape keys move it. Without that a smile is lit
//! like a face at rest, and has no folds.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;
use std::collections::HashMap;

/// What each of `moves` at full strength adds to each normal.
pub fn turns(points: &[Vector3], moves: &[Vec<Vector3>], index: &[u32]) -> Vec<Vec<Vector3>> {
    // Where the chart has a seam two points are one. Lips touch, and are not: they part.
    let mut known = HashMap::new();
    let one: Vec<usize> = (0..points.len())
        .map(|i| {
            let first = moves.first().map_or(Vector3::ZERO, |by| by[i]);
            let place = [points[i], first].map(|p| p.to_array().map(f64::to_bits));
            *known.entry(place).or_insert(i)
        })
        .collect();
    let normals = |by: Option<&Vec<Vector3>>| {
        // Half the way: few movements ever go all of it, and a normal turns less and less.
        let at = |i: usize| points[i] + by.map_or(Vector3::ZERO, |by| by[i] * 0.5);
        let mut sums = vec![Vector3::ZERO; points.len()];
        for t in index.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| one[i as usize]);
            let across = (at(b) - at(a)).cross(at(c) - at(a));
            for i in [a, b, c] {
                sums[i] += across;
            }
        }
        let sums = one.iter().map(|&i| sums[i].normalize_or(Vector3::ZERO));
        sums.collect::<Vec<_>>()
    };
    let rest = normals(None);
    let turn = |by| {
        let moved = normals(Some(by)).into_iter().zip(&rest);
        moved.map(|(n, r)| (n - r) * 2.).collect()
    };
    moves.iter().map(turn).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{Move, Move::*, MOVES};
    use crate::rig_fixture::face;

    #[test]
    fn every_movement_turns_the_skin_it_moves() {
        for name in ["kael", "lyra"] {
            let skin = face(name);
            let turned = turns(&skin.points, &skin.moves, &skin.index);
            for (key, by) in skin.names.iter().zip(&turned) {
                let most = by.iter().map(|n| n.length()).fold(0., f64::max);
                assert!(most > 0.1, "{name} {key}: at most {most:.2}");
            }
        }
    }

    #[test]
    fn no_movement_turns_skin_inside_out() {
        for name in ["kael", "lyra"] {
            let skin = face(name);
            let single = MOVES.iter().map(|&m| vec![m]);
            let pairs = [
                [jaw_drop, lip_corner_puller_l],
                [jaw_drop, lip_pucker],
                [jaw_drop, lip_funneler],
                [eyes_closed, lid_tightener],
                [brow_lowerer, nose_wrinkler],
            ];
            let pairs = pairs.map(|pair: [Move; 2]| pair.map(|m| MOVES[m as usize]).to_vec());
            for moves in single.chain(pairs) {
                // A few folds inside the lips and behind the lids do, which nobody sees.
                let part = skin.inside_out(&moves);
                assert!(part < 0.001, "{name} {moves:?}: {part:.4} of the skin");
            }
        }
    }
}
