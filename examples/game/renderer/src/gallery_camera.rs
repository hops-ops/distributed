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
    let mut length = flat.hypot(dy);
    let (u, v) = (dx / flat, dz / flat);
    // The orbit targets the player's waist, 75 cm above the bed. The
    // roof must clear the sight line to their head too, including when
    // the camera is still outside the entrance. Allow for a low arch
    // immediately above the player (for example at the apex of a jump).
    let head = cuts
        .roof_at(&terrain.heights, [x as f32, -z as f32])
        .filter(|r| y < f64::from(r.base))
        .map_or(1.12, |r| (f64::from(r.base) - y - 0.08).clamp(0., 1.12));
    let mut from_head = f64::INFINITY;
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    let mut distance = 0.;
    let mut covered = false;
    let steps = (length / 0.10).ceil() as u32;
    let step = length / f64::from(steps);
    for i in 1..=steps {
        let d = step * f64::from(i);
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
                from_head = from_head.min((f64::from(cap.base) - 0.08 - y - head) / d);
                // Frame the player inside the passage. Ease back out to
                // the full orbit as the entrance recedes behind them.
                length = length.min(d + 4.8);
                // A lens grazing the underside still leaves a slab across
                // much of the picture, particularly along a cell boundary
                // with a lower slab on one side. Look down the corridor.
                upper = upper.min(0.11 + (d - 0.3).max(0.) * 0.15);
            }
        }
        // At this range a ray starting at the head ends at the same
        // lens as the waist ray if its slope is head / d less steep.
        upper = upper.min(from_head + head / d);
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
        // Include the approach to the entrance, where a valid ray to the
        // waist alone used to leave the head hidden by the lip of the cut.
        for [x, dx] in [[-7., 6.], [-4.9, 6.], [-2., -6.], [-7., -6.]] {
            let [h, v, b] = fit(&terrain, cuts, [x, -2.05, -4.5], [dx, 6., 0.]).unwrap();
            assert!(h.abs() > 2. && h.signum() == dx.signum() && b.abs() < 1e-6);
            assert!(v < 0.6, "camera brushes the ceiling: {h} {v}");
            for n in 1..=100 {
                let k = f64::from(n) / 100.;
                let p = [(x + h * k) as f32, 4.5];
                let y = (-2.05 + v * k) as f32;
                assert!(y > terrain.surface(p[0], p[1]).unwrap().0 + 0.08);
                if let Some(cap) = cuts.roof_at(&terrain.heights, p) {
                    assert!(y < cap.base - 0.16);
                    assert!(y + (1. - k as f32) * 1.05 < cap.base, "x={x} point={p:?}");
                }
            }
        }
    }
}
