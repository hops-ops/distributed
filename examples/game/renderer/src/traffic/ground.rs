//! Compact analytic contact shadows for the nearest people and vehicles.
//! All coordinates are in room-relative world metres, like the ground mesh.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
use game_sim::mobpit::street::Kind;
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};

pub(crate) const VEHICLES: usize = 16;
pub(crate) const PEOPLE: usize = 16;
pub(crate) const PERSON_START: usize = 1 + 2 * VEHICLES;
pub(crate) const TREAD_START: usize = PERSON_START + PEOPLE;
pub(crate) const TREAD_END: usize = TREAD_START + super::tyres::ROWS;
pub(crate) const VEHICLE_START: usize = TREAD_END;
pub(crate) const SOLES_START: usize = VEHICLE_START + 2 * VEHICLES;
pub(crate) const ROWS: usize = SOLES_START + 3 * PEOPLE;
pub(crate) type Contacts = [[f32; 4]; ROWS];
pub(crate) const EMPTY: Contacts = [[0.; 4]; ROWS];

/// A compact, process-local identity. The controlled player's alias is
/// chosen by the caller before both selection and pose upload.
pub(crate) fn identity(key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    key.hash(&mut hash);
    hash.finish()
}

#[derive(Clone, Copy)]
pub(crate) struct Rank {
    pub mine: bool,
    pub creature: bool,
    pub distance: f64,
    pub identity: u64,
}

impl Rank {
    fn before(self, other: Self) -> bool {
        other
            .mine
            .cmp(&self.mine)
            .then_with(|| self.creature.cmp(&other.creature))
            .then_with(|| self.distance.total_cmp(&other.distance))
            .then_with(|| self.identity.cmp(&other.identity))
            .is_lt()
    }
}

/// Keep the nearest qualifying sixteen in order, without allocating or
/// sorting the entire room population each frame.
pub(crate) struct Nearest<T: Copy> {
    entries: [Option<(Rank, T)>; PEOPLE],
}

impl<T: Copy> Default for Nearest<T> {
    fn default() -> Self {
        Self {
            entries: [None; PEOPLE],
        }
    }
}

impl<T: Copy> Nearest<T> {
    pub fn insert(&mut self, rank: Rank, value: T) {
        let index = self
            .entries
            .partition_point(|entry| entry.is_some_and(|(old, _)| old.before(rank)));
        if index < PEOPLE {
            self.entries.copy_within(index..PEOPLE - 1, index + 1);
            self.entries[index] = Some((rank, value));
        }
    }

    pub fn into_iter(self) -> impl Iterator<Item = (Rank, T)> {
        self.entries.into_iter().flatten()
    }
}

/// The four visual wheel contacts, in suspension order: front left/right,
/// rear left/right. The mesh's lower rubber is flattened with tyre damage,
/// and each wheel receives its own suspension lift before the chassis tilts.
pub(crate) fn wheel_points(
    kind: Kind,
    at: V,
    rotation: Q,
    travel: [f32; 4],
    flat: [f32; 4],
) -> [V; 4] {
    let half = f64::from(kind.chassis().axles) * 0.5;
    let track = f64::from(kind.half_track());
    std::array::from_fn(|i| {
        let x = if i < 2 { half } else { -half };
        let z = if i % 2 == 0 { -track } else { track };
        let y = if kind.enclosed() {
            f64::from(travel[i] + flat[i])
        } else {
            0.
        };
        at + rotation * V::new(x, y, z)
    })
}

/// Locate the actual support surface, separately from the tyre's vertical
/// gap. An unsupported or overhead floor must not create a dark contact.
pub(crate) fn vehicle(
    rows: &mut Contacts,
    slot: usize,
    wheels: [V; 4],
    floor: impl Fn(V) -> Option<f64>,
) {
    let mut height = [0.; 4];
    let mut gap = [2.; 4];
    for (i, wheel) in wheels.into_iter().enumerate() {
        height[i] = (wheel.y - 0.018) as f32;
        if let Some(h) = floor(wheel).filter(|h| h.is_finite() && *h <= wheel.y + 0.10) {
            height[i] = h as f32;
            // The car's render root stands 18 mm higher than the room capsule.
            gap[i] = (wheel.y - h - 0.018).clamp(0., 2.) as f32;
        }
    }
    let at = VEHICLE_START + slot * 2;
    rows[at] = height;
    rows[at + 1] = gap;
}

/// One row per heel/toe XZ pair, then one row with their corresponding heights.
/// In the older capsule row the radius is negative when we've seen a rig.
pub(crate) fn soles(rows: &mut Contacts, slot: usize, points: [[V; 2]; 2]) {
    if points.iter().flatten().any(|p| !p.is_finite()) {
        return;
    }
    let at = SOLES_START + slot * 3;
    for (row, [heel, toe]) in rows[at..at + 2].iter_mut().zip(points) {
        *row = [heel.x, heel.z, toe.x, toe.z].map(|v| v as f32);
    }
    rows[at + 2] = [
        points[0][0].y,
        points[0][1].y,
        points[1][0].y,
        points[1][1].y,
    ]
    .map(|v| v as f32);
    rows[PERSON_START + slot][2] = -rows[PERSON_START + slot][2].abs();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_is_bounded_and_prioritizes_the_local_player_and_people() {
        assert_eq!(identity("controlled"), identity("controlled"));
        assert_ne!(identity("controlled"), identity("resident"));
        let mut nearest = Nearest::default();
        for i in (0..100_u32).rev() {
            let rank = Rank {
                mine: i == 99,
                creature: i < 20,
                distance: f64::from(i),
                identity: u64::from(i),
            };
            nearest.insert(rank, i);
        }
        let selected: Vec<_> = nearest.into_iter().map(|(_, i)| i).collect();
        assert_eq!(selected.len(), PEOPLE);
        assert_eq!(selected[0], 99);
        assert_eq!(&selected[1..], &(20..35).collect::<Vec<_>>());
    }

    #[test]
    fn wheel_heights_follow_ridges_and_suspension_without_inventing_floors() {
        let tilt = Q::from_rotation_z(0.12) * Q::from_rotation_x(0.035);
        let wheels = wheel_points(
            Kind::Car,
            V::new(3., 1., 4.),
            tilt,
            [0.0, 0.12, -0.02, 0.],
            [0., 0., 0.06, 0.],
        );
        assert!(wheels[0].y > wheels[3].y);
        assert!(wheels[1].y > wheels[0].y);
        let lowered_floor = wheels[2].y - 0.018 - 0.30;
        let mut rows = EMPTY;
        vehicle(&mut rows, 0, wheels, |p| {
            if p == wheels[0] {
                Some(p.y + 1.)
            } else if p == wheels[1] {
                Some(p.y - 0.018)
            } else if p == wheels[2] {
                Some(lowered_floor)
            } else {
                None
            }
        });
        assert!(rows[VEHICLE_START + 1]
            .iter()
            .zip([2., 0., 0.3, 2.])
            .all(|(a, b)| (*a - b).abs() < 1e-6));
        assert_eq!(rows[VEHICLE_START][1], (wheels[1].y - 0.018) as f32);
        assert_eq!(rows[VEHICLE_START][2], lowered_floor as f32);
        assert!(rows[TREAD_START..TREAD_END].iter().all(|r| *r == [0.; 4]));
    }

    #[test]
    fn two_people_on_different_floors_have_separate_sole_rows() {
        let mut rows = EMPTY;
        for i in 0..2 {
            rows[PERSON_START + i] = [2., 4., 0.334, i as f32 * 3.];
            let y = i as f64 * 3.;
            soles(
                &mut rows,
                i,
                [
                    [V::new(2.1, y, 3.9), V::new(2.1, y + 0.07, 4.17)],
                    [V::new(1.9, y + 0.09, 4.04), V::new(1.9, y, 4.31)],
                ],
            );
        }
        assert_eq!(rows[PERSON_START][2], -0.334);
        assert_eq!(rows[SOLES_START], [2.1, 3.9, 2.1, 4.17]);
        assert_eq!(rows[SOLES_START + 2], [0., 0.07, 0.09, 0.]);
        assert_eq!(rows[SOLES_START + 5], [3., 3.07, 3.09, 3.]);
        assert_eq!(ROWS, 225);
    }
}
