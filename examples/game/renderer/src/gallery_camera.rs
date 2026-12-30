//! Fit the sight line into the visible gap between the bed and the roof.
//! A shorter boom alone puts the camera on the player's back as soon as
//! they enter a low tunnel. Adjust the pitch first, preserving the yaw.
use game_sim::mobpit::{earth::Excavation, RoomTerrain};

pub(crate) fn fit(
    terrain: &RoomTerrain,
    cuts: &Excavation,
    [x, y, z]: [f64; 3],
    [dx, dy, dz]: [f64; 3],
) -> Option<[f64; 3]> {
    let flat = dx.hypot(dz);
    if !cuts.has_gallery() || flat < 0.01 {
        return None;
    }
    let length = flat.hypot(dy);
    let (u, v) = (dx / flat, dz / flat);
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    let mut distance = 0.;
    let mut covered = false;
    let steps = (length / 0.12).ceil() as u32;
    for i in 1..=steps {
        let d = length * f64::from(i) / f64::from(steps);
        let p = [(x + u * d) as f32, -(z + v * d) as f32];
        let Some((bed, _)) = terrain.surface(p[0], p[1]) else {
            break;
        };
        let mut lower = (f64::from(bed) + 0.24 - y) / d;
        let mut upper = f64::INFINITY;
        if let Some(cap) = cuts.roof_at(&terrain.heights, p) {
            covered = true;
            if y >= f64::from(cap.top) {
                lower = lower.max((f64::from(cap.top) + 0.22 - y) / d);
            } else {
                upper = (f64::from(cap.base) - 0.22 - y) / d;
            }
        }
        // The common pitch interval only shrinks along the ray. Stop
        // before a wall rather than looking through it from the far side.
        if hi.min(upper) < lo.max(lower) {
            break;
        }
        lo = lo.max(lower);
        hi = hi.min(upper);
        distance = d;
        if distance.hypot(distance * (dy / flat).clamp(lo, hi)) >= length {
            break;
        }
    }
    if !covered || distance == 0. {
        return None;
    }
    let pitch = (dy / flat).clamp(lo, hi);
    let d = distance.min(length / pitch.hypot(1.));
    Some([d * u, d * pitch, d * v])
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{PitRoomContext, RoomMovement, DEFAULT_SEED};

    #[test]
    fn the_boom_looks_along_the_passage_and_stops_before_its_end() {
        let mut room = RoomMovement::new(PitRoomContext {
            x: 4,
            y: 0,
            seed: DEFAULT_SEED,
        });
        for x in [4.5, -2.] {
            let z = room.terrain().surface(x, 4.5).unwrap().0;
            let plan = room
                .plan_bore([x, 4.5, z], [-1., 0., 0.], false, &room.colliders())
                .unwrap();
            room.set_cuts(plan.cuts);
        }
        let terrain = room.terrain();
        let cuts = room.cuts();
        for [x, dx] in [[-7., 6.], [-2., -6.], [-7., -6.]] {
            let [h, v, b] = fit(&terrain, cuts, [x, -1.75, -4.5], [dx, 6., 0.]).unwrap();
            assert!(h.abs() > 2. && h.signum() == dx.signum() && b.abs() < 1e-6);
            for n in 1..=100 {
                let k = f64::from(n) / 100.;
                let p = [(x + h * k) as f32, 4.5];
                let y = (-1.75 + v * k) as f32;
                assert!(y > terrain.surface(p[0], p[1]).unwrap().0 + 0.08);
                if let Some(cap) = cuts.roof_at(&terrain.heights, p) {
                    assert!(y < cap.base - 0.16);
                }
            }
        }
    }
}
