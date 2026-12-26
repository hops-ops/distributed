//! Faceted, fractured rock inside the simulation's solid envelopes. Angular
//! ribs continue through the beds, while cavities and recent spalls vary by layer.
use super::{lerp, unit, Geometry};
use distributed_game_world::water::spring::Outcrop;
use game_sim::mobpit::RoomTerrain;
use std::f32::consts::TAU;

const CORNERS: usize = 9;

pub(super) fn shoulder(mesh: &mut Geometry, r: Outcrop, terrain: &RoomTerrain) {
    let seed = r.seed;
    let origin = r.center;
    let azimuth = unit(seed) * TAU;
    let dark = unit(seed ^ 49);
    let brown = [0.44, 0.35, 0.26];
    let slate = [0.21, 0.245, 0.26];
    let rock = std::array::from_fn::<_, 3, _>(|j| lerp(brown[j], slate[j], dark));
    let mut floor = terrain.surface(origin[0], origin[1]).map_or(-1., |v| v.0);
    let ribs = std::array::from_fn::<_, CORNERS, _>(|i| {
        let n = seed ^ (i as u32 * 751);
        let a = azimuth + TAU * (i as f32 + unit(n) * 0.38) / CORNERS as f32;
        let d = 0.87 + 0.13 * unit(n ^ 44);
        let axis = [a.cos() * d, -a.sin() * d];
        if let Some((h, _)) = terrain.surface(
            origin[0] + axis[0] * r.radius,
            origin[1] + axis[1] * r.radius,
        ) {
            floor = floor.min(h);
        }
        (axis, unit(n ^ 219))
    });
    floor = floor.min(r.top - 0.26) - 0.09;
    let rise = r.top - floor;
    let bias = (unit(seed ^ 101) - 0.5) * 0.19;
    let drift = azimuth + 0.42 * TAU;
    let strike = [drift.cos(), drift.sin()];
    let mut last = [[0.; 3]; CORNERS];
    // Broad sloping shelves with an occasional split between beds.
    let sheets = [
        (0., 1.),
        (0.25, 0.99),
        (0.39, 0.92),
        (0.42, 0.97),
        (0.65, 0.91),
        (0.69, 0.79),
        (0.87, 0.82),
        (0.99, 0.66),
    ];
    for (j, (t, footprint)) in sheets.into_iter().enumerate() {
        let layer = seed ^ (j as u32 * 2113);
        let mut next = [[0.; 3]; CORNERS];
        let offset = t * t * bias;
        for (i, (axis, rib)) in ribs.iter().enumerate() {
            let key = layer ^ (i as u32 * 109);
            let d = (footprint - 0.065 * unit(key)).min(1. - offset.abs());
            let pitch = (axis[0] * strike[0] + axis[1] * strike[1]) * 0.048;
            let fracture = (*rib - 0.5) * 0.074 + (unit(key ^ 77) - 0.5) * 0.026;
            let y = (t + (pitch + fracture) * (0.5 + 0.5 * t)).min(1.);
            next[i] = [
                origin[0] + r.radius * (axis[0] * d + offset * strike[0]),
                floor + rise * y,
                origin[1] + r.radius * (axis[1] * d + offset * strike[1]),
            ];
        }
        if j != 0 {
            let band = if matches!(j, 3 | 6) {
                0.69
            } else {
                0.92 + 0.16 * unit(layer ^ 79)
            };
            for i in 0..CORNERS {
                let k = (i + 1) % CORNERS;
                let light = band * (0.78 + 0.31 * ribs[i].1);
                mesh.face(
                    &[last[i], last[k], next[k], next[i]],
                    rock.map(|v| v * light),
                );
            }
        }
        last = next;
    }
    for i in 0..CORNERS {
        mesh.face(
            &[
                last[i],
                last[(i + 1) % CORNERS],
                [origin[0], r.top, origin[1]],
            ],
            rock.map(|v| v * 1.14),
        );
    }
}
