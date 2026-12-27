//! Submerged plants move with the current and change with the season.
//! Unlike the trees on the bank, they need no fire, harvest, raindrop or
//! close-crown substitutions. Keep dense beds in independently drawable
//! patches so the camera never upgrades a whole underwater room at once.
use super::{Cover, Root, HALF, ROOM_SIZE};
use distributed_game_world::botany::{Detail, Season};
use game_sim::mobpit::earth::Excavation;

const SIDE: usize = 4;
const WIDTH: f32 = ROOM_SIZE / SIDE as f32;
const MAX_ROOTS: usize = 80;

#[derive(PartialEq)]
pub(crate) struct Bed {
    pub slot: (usize, usize),
    center: [f32; 2],
    roots: Vec<Root>,
}

/// Partition only fully submerged specimens. In particular, keep floating
/// organs in the batch that assigns the room's water phase to their stems.
pub(crate) fn partition(roots: &mut Vec<Root>) -> Vec<Bed> {
    let submerged = |r: &Root| {
        let info = r.species.info();
        info.submerged() && !info.floating() && r.strand.is_none() && r.pebble.is_none()
    };
    // A sparse pool already fits in the ordinary ground cover upload.
    if roots
        .iter()
        .filter(|r| submerged(r))
        .nth(MAX_ROOTS)
        .is_none()
    {
        return Vec::new();
    }
    let mut patches: [Vec<Root>; SIDE * SIDE] = std::array::from_fn(|_| Vec::new());
    let cell = |x: f32| (((x + HALF) / WIDTH) as usize).min(SIDE - 1);
    roots.retain(|r| {
        if !submerged(r) {
            return true;
        }
        patches[cell(r.position[0]) + SIDE * cell(r.position[2])].push(*r);
        false
    });
    let mut result = Vec::new();
    for (index, roots) in patches.into_iter().enumerate() {
        let center = [index % SIDE, index / SIDE].map(|n| (n as f32 + 0.5) * WIDTH - HALF);
        for (part, chunk) in roots.chunks(MAX_ROOTS).enumerate() {
            result.push(Bed {
                slot: (index, part),
                center,
                roots: chunk.to_vec(),
            });
        }
    }
    result
}

impl Bed {
    /// Distance to the footprint, rather than its centre. Keep the best
    /// silhouettes around both the swimmer and the orbiting camera.
    pub fn distance(&self, eye: [f32; 2], player: [f32; 2]) -> f32 {
        let distance = |point: [f32; 2]| {
            let [dx, dz] =
                [0, 1].map(|i| ((point[i] - self.center[i]).abs() - WIDTH * 0.5).max(0.));
            dx.hypot(dz)
        };
        distance(eye).min(distance(player))
    }

    pub fn detail(distance: f32, previous: Option<Detail>) -> Detail {
        if distance < 10. || (previous == Some(Detail::Near) && distance < 14.) {
            Detail::Near
        } else if distance < 22. || (previous == Some(Detail::Mid) && distance < 27.) {
            Detail::Mid
        } else {
            Detail::Far
        }
    }

    pub fn changed(&self, before: &Excavation, after: &Excavation) -> bool {
        self.roots.iter().any(|r| {
            let [x, _, y] = r.position;
            before.disturbed(x, y) != after.disturbed(x, y)
        })
    }

    pub fn surviving(&self, detail: Detail, season: Season, cuts: &Excavation) -> Cover {
        let mut roots = self.roots.clone();
        roots.retain(|r| !cuts.disturbed(r.position[0], r.position[2]));
        for root in &mut roots {
            root.state.season = season;
        }
        Cover::grow_detail(&roots, detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habitat::{grow_cover, plants};
    use distributed_game_world::botany::Species;
    use game_sim::mobpit::{pit_room, terrain, PitRoomContext, DEFAULT_SEED};

    #[test]
    fn deep_beds_preserve_every_root_and_the_full_detail_mesh() {
        for (x, y) in [(6, 8), (6, 9), (6, 10), (-16, 29)] {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let mut roots = plants(&ctx, &pit_room(&ctx), &terrain(&ctx));
            let mut expected = roots.clone();
            let beds = partition(&mut roots);
            assert!(!beds.is_empty(), "{x},{y}");
            let mut actual = roots.clone();
            for bed in &beds {
                assert!(bed.roots.len() <= MAX_ROOTS);
                for r in &bed.roots {
                    let p = [r.position[0], r.position[2]];
                    assert!(bed.distance(p, p) < 1e-4);
                }
                actual.extend_from_slice(&bed.roots);
            }
            actual.sort_by_key(|r| r.seed);
            expected.sort_by_key(|r| r.seed);
            assert_eq!(actual, expected);
            for detail in [Detail::Near, Detail::Mid, Detail::Far] {
                let season = Season::Summer;
                for root in expected.iter_mut().chain(&mut roots) {
                    root.state.season = season;
                }
                let (whole, _) = grow_cover(&expected, detail, &ctx);
                let (other, _) = grow_cover(&roots, detail, &ctx);
                let parts: Vec<_> = beds
                    .iter()
                    .map(|bed| {
                        bed.surviving(detail, season, &Default::default())
                            .triangle_count()
                    })
                    .collect();
                assert_eq!(
                    whole.triangle_count(),
                    other.triangle_count() + parts.iter().sum::<usize>()
                );
                let peak = *parts.iter().max().unwrap();
                eprintln!(
                    "{x},{y}: {detail:?} {} total, {} outside {} beds, largest {peak}",
                    whole.triangle_count(),
                    other.triangle_count(),
                    parts.len()
                );
                assert!(peak < 40_000);
            }
        }
    }

    #[test]
    fn digging_disturbs_only_the_affected_submerged_patch() {
        let mut room = game_sim::mobpit::RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        });
        let untouched = Excavation::default();
        let mut roots = vec![Root::new(Species::ScrollAlga, [7., -1., 0.], 2); MAX_ROOTS];
        roots.push(Root::new(Species::ScrollAlga, [-7., -1., 0.], 3));
        let beds = partition(&mut roots);
        let z = room.terrain().surface(7., 0.).unwrap().0;
        assert!(room.excavate([7., 0., z]));
        assert!(!beds[0].changed(&untouched, room.cuts()));
        assert!(beds[1].changed(&untouched, room.cuts()));
        let mesh = |cuts| beds[1].surviving(Detail::Near, Season::Summer, cuts);
        assert!(mesh(&untouched).triangle_count() > 0);
        assert_eq!(mesh(room.cuts()).triangle_count(), 0);
    }

    #[test]
    fn sparse_pools_and_floating_organs_keep_their_original_batch() {
        let alga = Root::new(Species::ScrollAlga, [-HALF, -3., HALF], 1);
        let lily = Root::new(Species::WhiteWaterLily, [1., -0.4, 2.], 2);
        let mut roots = vec![alga; MAX_ROOTS];
        roots.push(lily);
        let original = roots.clone();
        assert!(partition(&mut roots).is_empty());
        assert_eq!(roots, original);

        roots.push(Root { seed: 3, ..alga });
        let beds = partition(&mut roots);
        assert_eq!(roots, [lily]);
        assert_eq!(beds.len(), 2);
        assert_eq!(beds[0].slot, (SIDE * (SIDE - 1), 0));
        assert_eq!(beds[0].roots.len(), MAX_ROOTS);
        assert_eq!(beds[1].slot, (SIDE * (SIDE - 1), 1));
        assert_eq!(beds[1].roots[0].seed, 3);
    }

    #[test]
    fn diving_and_turning_keep_detail_through_a_patch_boundary() {
        let bed = Bed {
            slot: (12, 0),
            center: [-15., 15.],
            roots: Vec::new(),
        };
        let far = [15., -15.];
        let mut previous = None;
        for (x, expected) in [
            (-10., Detail::Near),
            (1., Detail::Near),
            (5., Detail::Mid),
            (13., Detail::Mid),
            (19., Detail::Far),
            (13., Detail::Far),
            (7., Detail::Mid),
            (1., Detail::Mid),
            (-1., Detail::Near),
        ] {
            for (eye, player) in [(far, [x, 14.]), ([x, 14.], far)] {
                assert_eq!(Bed::detail(bed.distance(eye, player), previous), expected);
            }
            previous = Some(expected);
        }
    }
}
