//! Leaf receivers from the visible cover mesh. This includes trained vines,
//! worked rows and hedges, whose final geometry differs from a wild root.
use distributed_game_world::botany::{Mesh, Organ};
use game_sim::mobpit::ROOM_SIZE;

const CELLS: usize = 20;
const COUNT: usize = CELLS * CELLS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaf {
    /// One vertex identifies the owning root when its crown is replaced.
    pub vertex: usize,
    pub points: [[f32; 3]; 3],
    pub wind: [[f32; 2]; 3],
}

impl Leaf {
    pub fn center(&self) -> [f32; 3] {
        let [a, b, c] = self.points;
        std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.)
    }
}

/// Keep one sky-facing catchment in each two-metre square. Work only on
/// mesh replacement, then retain the three exact wind coefficients and
/// coordinates needed to follow each candidate in the rain.
pub fn survey(mesh: &Mesh) -> Vec<Leaf> {
    let pts = mesh.positions.as_chunks::<3>().0;
    let wind = mesh.wind.as_chunks::<2>().0;
    let tris = mesh.indices.as_chunks::<3>().0;
    let mut best = vec![(f32::NEG_INFINITY, 0_usize); COUNT];
    for (index, tri) in tris.iter().enumerate() {
        let ids = tri.map(|i| i as usize);
        if !ids
            .iter()
            .all(|&i| matches!(mesh.organs[i], Organ::Leaf | Organ::UpperLeaf) && wind[i][1] >= 0.)
        {
            continue;
        }
        let [a, b, c] = ids.map(|i| pts[i]);
        let [u, v] = [b, c].map(|p| [p[0] - a[0], p[1] - a[1], p[2] - a[2]]);
        // Projected double area. Near-vertical blades shed each drop
        // immediately, even when their full surface area is substantial.
        let facing = (u[0] * v[2] - v[0] * u[2]).abs();
        if facing < 0.00085 {
            continue;
        }
        let nx = u[1] * v[2] - u[2] * v[1];
        let nz = u[0] * v[1] - u[1] * v[0];
        if nx * nx + nz * nz > 15. * facing * facing {
            continue;
        }
        let cell = |i: usize| {
            let mid = (a[i] + b[i] + c[i]) / 3.;
            (((mid / ROOM_SIZE + 0.5) * CELLS as f32) as usize).min(CELLS - 1)
        };
        let slot = &mut best[cell(0) + CELLS * cell(2)];
        // Prefer the top canopy over a broad lower leaf in its shadow.
        let score = (a[1] + b[1] + c[1]) / 3. + (facing * 12.).min(0.18);
        if score > slot.0 {
            *slot = (score, index);
        }
    }
    best.into_iter()
        .filter(|(score, _)| score.is_finite())
        .map(|(_, i)| {
            let tri = tris[i];
            Leaf {
                vertex: tri[0] as usize,
                points: tri.map(|v| pts[v as usize]),
                wind: tri.map(|v| wind[v as usize]),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habitat::{append_garden, CoverScars};
    use distributed_game_world::botany::{Detail, Season};
    use game_sim::mobpit::{living::GardenSite, RoomTerrain};

    #[test]
    fn trellis_tips_use_the_final_triangle_and_drop_out_when_submerged() {
        let bed = RoomTerrain {
            min_x: -20.,
            min_y: -20.,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![0.; 81 * 81],
        };
        let site = GardenSite {
            center: [7., -8.],
            east_west: true,
            seed: 39000,
        };
        let mut cover = Mesh::default();
        append_garden(
            &mut cover,
            &site,
            &bed,
            Detail::Near,
            Season::Summer,
            [1.; 3],
            [game_sim::mobpit::living::Planting::default(); 3],
            false,
            &CoverScars::default(),
        );
        let leaves = survey(&cover);
        assert!(!leaves.is_empty() && leaves.len() <= COUNT);
        assert!(leaves.iter().any(|l| l.center()[1] > 0.75), "{leaves:?}");
        let positions = cover.positions.as_chunks::<3>().0;
        let motion = cover.wind.as_chunks::<2>().0;
        for leaf in &leaves {
            assert!(cover.indices.as_chunks::<3>().0.iter().any(|tri| {
                tri.map(|v| positions[v as usize]) == leaf.points
                    && tri.map(|v| motion[v as usize]) == leaf.wind
            }));
        }
        for uv in cover.wind.as_chunks_mut::<2>().0 {
            uv[1] = -8.;
        }
        assert!(survey(&cover).is_empty());
    }
}
