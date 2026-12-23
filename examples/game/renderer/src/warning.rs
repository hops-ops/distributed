//! Project the slam onto standing surfaces. Reuse the same floor survey,
//! ice threshold and vertical reach as contact on the authority.
use game_sim::mobpit::{floor_patch, living, ring_dirs, FloorPatch, PitRoomContext};

#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub z: f32,
    pub reachable: bool,
}

fn sample(bed: f32, level: f32, ice: bool, base: f32, height: f32) -> Contact {
    let solid = living::ice_support(bed, level, ice);
    let feet = solid.unwrap_or(bed);
    Contact {
        z: if bed < -100. {
            base - 3.
        } else {
            feet.max(level + 0.025)
        },
        reachable: bed >= -100.
            && (solid.is_some() || level - bed <= living::SWIM_DEPTH)
            && living::within_slam_height(base, height, feet),
    }
}

pub fn survey(
    patch: &FloorPatch,
    base: f32,
    height: f32,
    seconds: f64,
    mut water: impl FnMut(PitRoomContext, [f32; 2]) -> (f32, bool),
) -> Vec<Contact> {
    let context = PitRoomContext {
        seed: patch.seed,
        x: patch.room_x,
        y: patch.room_y,
    };
    let dirs = ring_dirs(usize::from(patch.segments));
    floor_patch(patch)
        .into_iter()
        .enumerate()
        .map(|(i, bed)| {
            let n = i.saturating_sub(1);
            let d = if i == 0 {
                0.
            } else {
                patch.radius * (n / dirs.len() + 1) as f32 / f32::from(patch.rings)
            };
            let (dx, dy) = dirs[n % dirs.len()];
            let (owner, p) = living::water_owner(&context, [patch.x + d * dx, patch.y + d * dy]);
            let (level, broken) = water(owner, p);
            let ice = !broken
                && bed >= -100.
                && level - bed > 0.035
                && living::ice_thickness(&owner, p, seconds) > 0.;
            sample(bed, level, ice, base, height)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposed_ground_and_ice_warn_but_swimmers_holes_and_high_ledges_do_not() {
        for (bed, frozen, visible) in [
            (-0.35, false, true),
            (-3., false, false),
            (-3., true, true),
            (-200., true, false),
            (3., false, false),
            (0.25, false, true),
        ] {
            let point = sample(bed, -0.2, frozen, 0., 1.);
            assert_eq!(point.reachable, visible, "bed={bed}, ice={frozen}");
            if visible {
                assert!(point.z >= bed.max(-0.2));
            }
        }
    }

    #[test]
    fn warning_uses_both_reservoirs_at_a_doorway() {
        let patch = FloorPatch {
            seed: 9,
            room_x: 6,
            room_y: 8,
            x: 2.,
            y: 19.5,
            radius: 3.,
            rings: 6,
            segments: 32,
        };
        let mut adjacent = false;
        let mut own = false;
        let contacts = survey(&patch, 0., 1., 20., |owner, p| {
            assert!(p.iter().all(|v| (-20.0..20.).contains(v)));
            adjacent |= owner.y == 9;
            own |= owner.y == 8;
            (-0.3, false)
        });
        assert!(adjacent && own);
        assert_eq!(contacts.len(), 193);
        assert!(contacts.iter().all(|p| p.z.is_finite()));
    }
}
