//! How the normals of a surface turn when its shape keys move it. Without that a smile is lit
//! like a face at rest, and has no folds. They also get longer and shorter: as long as the skin
//! around each point is large, with 1 for a face at rest. Where a movement pushes it together
//! there are creases (surface.wgsl).
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;
use std::collections::HashMap;

/// What each of `moves` at full strength adds to each normal. From `shape` on they are no
/// movements but the face that somebody has, which has no creases at rest.
pub fn turns(
    points: &[Vector3],
    moves: &[Vec<Vector3>],
    index: &[u32],
    shape: usize,
) -> Vec<Vec<Vector3>> {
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
        one.iter().map(|&i| sums[i]).collect::<Vec<_>>()
    };
    let rest = normals(None);
    let turn = |(key, by)| {
        let moved = normals(Some(by)).into_iter().zip(&rest);
        let turned = moved.map(|(n, r)| {
            let size = r.length().max(1e-12);
            if key < shape {
                (n - r) * 2. / size
            } else {
                (n.normalize_or(Vector3::ZERO) - r / size) * 2.
            }
        });
        turned.collect()
    };
    moves.iter().enumerate().map(turn).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{Move, Move::*, MOVES};
    use crate::rig_fixture::{face, Skin};

    #[test]
    fn every_movement_turns_the_skin_it_moves() {
        for name in ["kael", "lyra"] {
            let skin = face(name);
            let turned = turns(&skin.points, &skin.moves, &skin.index, usize::MAX);
            for (key, by) in skin.names.iter().zip(&turned) {
                let most = by.iter().map(|n| n.length()).fold(0., f64::max);
                assert!(most > 0.1, "{name} {key}: at most {most:.2}");
            }
        }
    }

    /// What a key adds to the length of the normals within 5 mm of a place, which is in
    /// millimetres from the middle of a face and up, as in surface.wgsl.
    fn longer(skin: &Skin, by: &[Vector3], [x, y]: [f64; 2]) -> f64 {
        let near = skin.chart.iter().enumerate().filter(|(_, uv)| {
            let [u, v] = uv.map(f64::from);
            ((u - 0.5) * 180. - x).hypot(v * 240. + 1470. - y) < 5.
        });
        let near: Vec<_> = near
            .map(|(i, _)| (skin.normals[i] + by[i]).length() - 1.)
            .collect();
        near.iter().sum::<f64>() / near.len() as f64
    }

    #[test]
    fn skin_is_pushed_together_where_a_face_has_creases() {
        let places = [
            ([20., 1640.], inner_brow_raiser, -0.03),
            ([7., 1612.], brow_lowerer, -0.2),
            ([54., 1600.], lip_corner_puller_l, -0.07),
            ([34., 1584.], cheek_raiser, -0.15),
            ([10., 1590.], nose_wrinkler, -0.2),
        ];
        for name in ["kael", "lyra"] {
            let skin = face(name);
            let shape = skin.names.iter().position(|n| n == "Jaw contour").unwrap();
            let turned = turns(&skin.points, &skin.moves, &skin.index, shape);
            for (place, key, most) in places {
                let key = MOVES[key as usize];
                let i = skin.names.iter().position(|n| n == key).unwrap();
                let much = longer(&skin, &turned[i], place);
                assert!(much < most, "{name} {key} at {place:?}: {much:.3}");
                // Somebody with another jaw or nose is not older.
                for own in &turned[shape..] {
                    let much = longer(&skin, own, place);
                    assert!(much > -0.02, "{name} at {place:?}: {much:.3}");
                }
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
