use super::Architecture;

/// Use one chart per opening so mullions do not interrupt the view behind
/// the panes. Glass carries the negative height/width ratio where other
/// surfaces have a nonnegative hearth influence. The adjacent cutaway data
/// and the metre-scale UVs in exported glTF files remain untouched.
pub(crate) fn project_windows(mesh: &Architecture, uv: &mut [f32], radiance: &mut [f32]) {
    let points = mesh.positions.as_chunks::<3>().0;
    for range in &mesh.windows {
        let panes = &points[range.clone()];
        let [origin, right, ..] = panes else { continue };
        let dx = right[0] - origin[0];
        let dz = right[2] - origin[2];
        let span = dx.hypot(dz);
        if span <= 1e-5 {
            continue;
        }
        let project = |p: &[f32; 3]| {
            let u = ((p[0] - origin[0]) * dx + (p[2] - origin[2]) * dz) / span;
            [u, p[1] - origin[1]]
        };
        let [width, height] = panes
            .iter()
            .map(project)
            .fold([0_f32; 2], |[w, h], [x, y]| [w.max(x), h.max(y)]);
        if height <= 1e-5 {
            continue;
        }
        // Each opening occupies one unit of a two-unit tile. Seed the
        // tile from its local corner so other buildings can stream or
        // change style without moving the drops on this one.
        let [x, y, z] = origin.map(|v| (v * 100.).round() as i32);
        let tile = game_sim::grid::mix(43, y as u32, x, z) % 64;
        for i in range.clone() {
            let [u, v] = project(&points[i]);
            uv[i * 2] = 2. * tile as f32 + u / width;
            uv[i * 2 + 1] = v / height;
            radiance[i * 2] = -height / width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::architecture::{BuildingStyle, Random, Region, Surface};

    #[test]
    fn a_window_keeps_one_view_behind_all_four_panes_at_any_orientation() {
        let style = BuildingStyle::regional(Region::Meadow, 2.5, &mut Random::new(13));
        for angle in [0., 1.3, -2.4] {
            let mut mesh = Architecture::default();
            style.emit(&mut mesh, [-14., 0.5, 17.], 2.5, angle, 11);
            let n = mesh.materials.len();
            let mut uv = vec![9.; n * 2];
            let mut radiance = vec![0.38; n * 2];
            project_windows(&mesh, &mut uv, &mut radiance);
            assert!(mesh.windows.len() >= 4);
            let mut tiles = std::collections::BTreeSet::new();
            for window in &mesh.windows {
                let offset = 2 * window.start;
                let tile = uv[offset];
                assert_eq!(tile % 2., 0.);
                tiles.insert(tile as u32);
                let mut chart = uv[offset..2 * window.end].to_vec();
                for x in chart.iter_mut().step_by(2) {
                    *x -= tile;
                }
                assert_eq!(chart.len(), 32);
                assert_eq!(&chart[..2], &[0., 0.]);
                assert!(chart[2] < 0.5 && chart[8] > 0.5);
                assert!((chart[2] + chart[8] - 1.).abs() < 1e-4);
                assert!(chart[5] < chart[25]);
                assert!((chart[8] - chart[24]).abs() < 1e-4);
                assert!((chart[28] - 1.).abs() < 1e-4);
                assert_eq!(chart[29], 1.);
                let aspect = radiance[offset];
                assert!(aspect.is_finite() && aspect < 0.);
                for i in window.clone() {
                    assert_eq!(mesh.materials[i], Surface::Crystal);
                    assert_eq!(radiance[2 * i], aspect);
                }
            }
            assert!(tiles.len() > 1);
            for (i, role) in mesh.materials.iter().enumerate() {
                assert_eq!(radiance[2 * i + 1], 0.38);
                if *role != Surface::Crystal {
                    assert_eq!(uv[i * 2], 9.);
                    assert_eq!(radiance[2 * i], 0.38);
                }
            }
        }
    }
}
