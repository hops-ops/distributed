//! Metre-scale projection shared by in-room and exported architecture.
use distributed_game_world::architecture::{add, Mesh, Surface};
use game_sim::arena::HALF;

/// Use metres for the facade projection, with one projection for every
/// vertex on a face. Faces have independent vertices, including on bevels.
pub(crate) fn facade_uv(mesh: &Mesh) -> Vec<f32> {
    let mut uv = vec![0.; mesh.positions.len() / 3 * 2];
    let point = |i: u32| {
        let j = i as usize * 3;
        [
            mesh.positions[j],
            mesh.positions[j + 1],
            mesh.positions[j + 2],
        ]
    };
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        let o = point(a);
        let delta = |i| add(point(i), o.map(|v| -v));
        let [x, y, z] = delta(b);
        let [u, v, w] = delta(c);
        let [nx, ny, nz] = [y * w - z * v, z * u - x * w, x * v - y * u].map(f32::abs);
        for i in [a, b, c] {
            let [x, y, z] = point(i);
            let [u, v] = if ny >= nx.max(nz) {
                [x, -z]
            } else if nx > nz {
                [-z, y]
            } else {
                [x, y]
            };
            let index = i as usize * 2;
            // Caldera's basalt recipe shears the strata by -U. In the narrow
            // coastal wall strips, counter that shear to lay the bedding
            // along the exposed sedimentary ledges.
            let coastal_face = mesh.materials[i as usize] == Surface::Rock
                && x.abs().max(z.abs()) >= HALF - 0.001
                && ny < nx.max(nz);
            uv[index] = u / 1.5;
            uv[index + 1] = (v + if coastal_face { u } else { 0. }) / 1.5;
        }
    }
    uv
}
