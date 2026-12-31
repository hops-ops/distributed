//! Keep the full gameplay neighbourhood ready on a handoff. A newly
//! exposed outer row starts two room widths from the crossing. It can be
//! meshed incrementally without delaying the local step, camera or wake.
use distributed_game_three::visibility::Forecast;
use game_sim::{
    arena::HALF,
    mobpit::{RoomTerrain, PASSAGE, TERRAIN_CELL},
};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Weak},
};

type Address = (i32, i32);
type Focus = (u32, i32, i32);

const RANGE: i32 = 2;
pub(crate) const MAX_ROOMS: usize = (2 * RANGE as usize + 1).pow(2);

/// Orbiting the player repeatedly crosses the same detail thresholds.
/// Keep recent geometry alive (and thus its resident GPU buffers) within
/// a single byte budget across walls, plants and rooms. Each room owns
/// its weak lookups so replacing or damaging one cannot resurrect an
/// obsolete mesh.
pub(crate) struct MeshCache {
    // The store only needs to retain a strong reference. Each caller
    // keeps its own typed weak reference and controls invalidation.
    recent: VecDeque<(usize, Arc<dyn std::any::Any>)>,
    remaining: usize,
    limit: usize,
}

impl MeshCache {
    pub fn new(limit: usize) -> Self {
        Self {
            recent: VecDeque::new(),
            remaining: limit,
            limit,
        }
    }

    pub fn remember<T: 'static>(&mut self, data: &Arc<T>, bytes: usize) -> Weak<T> {
        if bytes == 0 || bytes > self.limit {
            return Weak::new();
        }
        while self.remaining < bytes {
            self.remaining += self.recent.pop_front().unwrap().0;
        }
        self.remaining -= bytes;
        self.recent.push_back((bytes, data.clone()));
        Arc::downgrade(data)
    }
}

/// Height samples can arrive before a focus change or wait here until
/// a pending outer room is built. Keep one window at most (~774 KiB).
/// The local renderer still builds the layout and all live room state.
#[derive(Default)]
pub(crate) struct TerrainCache(Vec<(Focus, RoomTerrain)>);

impl TerrainCache {
    pub fn stage(&mut self, key: Focus, heights: Vec<f32>) -> bool {
        let edge = HALF + PASSAGE;
        let n = (2. * edge / TERRAIN_CELL) as usize + 1;
        if heights.len() != n * n || !heights.iter().all(|v| v.is_finite()) {
            return false;
        }
        self.remember(
            key,
            RoomTerrain {
                min_x: -edge,
                min_y: -edge,
                cell: TERRAIN_CELL,
                nx: n as u16,
                ny: n as u16,
                heights,
            },
        );
        true
    }

    pub fn remember(&mut self, key: Focus, ground: RoomTerrain) {
        self.0.retain(|(k, _)| *k != key);
        if self.0.len() == MAX_ROOMS {
            self.0.remove(0);
        }
        self.0.push((key, ground));
    }

    pub fn get(&self, key: Focus) -> Option<&RoomTerrain> {
        self.0
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, terrain)| terrain)
    }

    pub fn take(&mut self, key: Focus) -> Option<RoomTerrain> {
        let index = self.0.iter().position(|(k, _)| *k == key)?;
        Some(self.0.remove(index).1)
    }
}

pub(crate) struct RoomWindow {
    pub wanted: HashSet<Address>,
    pub immediate: Vec<Address>,
    // Sorted furthest first so the next build comes off the end.
    pub pending: Vec<Address>,
}

// The incoming strip starts 80 m beyond the player at a handoff. Leave a
// few metres for its upload, and taper down to the normal visibility at
// the outskirts where the water and wildlife draws end earlier.
pub(crate) const CITY_REACH: f64 = 76.;
pub(crate) const HABITAT_REACH: f64 = 49.;

/// Maximum projected deviation from the full mesh, in render pixels.
pub(crate) fn error_pixels(tier: u8) -> f64 {
    [4., 2.4, 1.25, 0.6][usize::from(tier.min(3))]
}

pub(crate) fn visibility(block: Option<Address>, x: f64, y: f64) -> f64 {
    let Some((i, j)) = block else {
        return HABITAT_REACH;
    };
    let size = f64::from(game_sim::arena::HALF) * 2.;
    let far = (f64::from(i) * size + x)
        .abs()
        .max((f64::from(j) * size + y).abs());
    (2.5 * size - far).clamp(HABITAT_REACH, CITY_REACH)
}

/// How much of itself a room still shows this far off. It is out of sight before it is
/// dropped at `retire`, and before it leaves the window behind a hero who crosses a doorway.
pub(crate) fn kept(distance: f64, retire: f64) -> f64 {
    let gone = retire.min(4. * f64::from(game_sim::arena::HALF)) - 0.5;
    let t = ((gone - distance) / 8.).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl RoomWindow {
    pub fn plan(
        old: Option<Focus>,
        (seed, x, y): Focus,
        present: impl Fn(Address) -> bool,
    ) -> Self {
        let same_world = old.is_some_and(|(s, _, _)| seed == s);
        let previous = old.filter(|&(_, a, b)| same_world && a.abs_diff(x).max(b.abs_diff(y)) == 1);
        let mut wanted = HashSet::new();
        let mut immediate = Vec::new();
        let mut pending = Vec::new();
        for dy in -RANGE..=RANGE {
            for dx in -RANGE..=RANGE {
                let (Some(rx), Some(ry)) = (x.checked_add(dx), y.checked_add(dy)) else {
                    continue;
                };
                let pos = (rx, ry);
                // Training rooms contain all their own scenery, including
                // the full range past the edge of the walkable apron.
                if pos != (x, y)
                    && (game_sim::mobpit::arms::yard::practice((x, y))
                        || game_sim::mobpit::arms::yard::practice(pos))
                {
                    continue;
                }
                wanted.insert(pos);
                if same_world && present(pos) {
                    continue;
                }
                // A second crossing can arrive before a row is finished.
                // Complete any missing rooms in the shared window now.
                if previous
                    .is_some_and(|(_, a, b)| rx.abs_diff(a).max(ry.abs_diff(b)) > RANGE as u32)
                {
                    pending.push(pos);
                } else {
                    immediate.push(pos);
                }
            }
        }
        pending.sort_unstable_by_key(|&(a, b)| std::cmp::Reverse((a - x).pow(2) + (b - y).pow(2)));
        Self {
            wanted,
            immediate,
            pending,
        }
    }
}

/// Local distances to all selected cells, independent of whether a watch
/// is open there. Ties are stable across hash-map layouts and replays.
#[derive(Clone, Copy)]
pub(crate) struct Demand {
    pub room: Address,
    pub now: f64,
    pub ahead: f64,
}

impl Demand {
    pub fn new(view: Forecast, focus: Address, room: Address) -> Self {
        let half = f64::from(HALF);
        let delta = |from, to| (f64::from(to) - f64::from(from)) * 2. * half;
        let center = [delta(focus.0, room.0), delta(focus.1, room.1)];
        let [now, ahead] = view.distances(center, [half; 2]);
        Self { room, now, ahead }
    }

    // The local area always wins. Farther away, prefer the direction of
    // travel while keeping nearby rooms ready through a sudden reversal.
    pub fn priority(&self, other: &Self) -> std::cmp::Ordering {
        let score = |d: &Self| d.now + d.now.min(d.ahead);
        (self.now >= 7.)
            .cmp(&(other.now >= 7.))
            .then_with(|| score(self).total_cmp(&score(other)))
            .then_with(|| self.now.total_cmp(&other.now))
            .then_with(|| self.room.cmp(&other.room))
    }
}

/// At a corner several rooms can cross a detail threshold together.
/// A cold start and the near field must always be complete. Beyond that,
/// keep the current mesh until there is budget to replace it. Re-evaluate
/// every frame so a player turning back leaves no obsolete work queued.
pub(crate) struct StreamBudget {
    pub cold: bool,
    pub busy: bool,
}

impl StreamBudget {
    pub fn admit(&mut self, urgent: bool) -> bool {
        let ready = self.cold || urgent || !self.busy;
        self.busy = true;
        ready
    }

    /// Prefetch dense reef detail in spare streaming frames well before
    /// the close-visibility threshold. During the initial cold frame only
    /// the already-close reef should prepare its dense mesh.
    pub fn admit_reef_detail(&mut self, distance: f32, close: bool) -> bool {
        distance < 27. && (!self.cold || close) && self.admit(close)
    }
}

/// Limit CPU skinning for first-use bounding spheres across the crowd.
/// One oversized garment must still be able to make progress on its own.
#[derive(Default)]
pub(crate) struct SkinBudget(usize);

impl SkinBudget {
    pub fn admit(&mut self, vertices: usize) -> bool {
        let next = self.0 + vertices;
        if self.0 != 0 && next > 8_000 {
            return false;
        }
        self.0 = next;
        true
    }
}

/// Flames, blade loss and ground glow use the live field. Rebuilding all
/// understory geometry for each metre the fire crosses stalls two frames.
/// First damage is immediate. During sustained spread, collect changes
/// for at most three world ticks (0.75 s), including the final quiet edge.
#[derive(Default)]
pub(crate) struct CoverRefresh {
    pending: bool,
    last: Option<u64>,
}

impl CoverRefresh {
    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn dirty(&mut self) {
        self.pending = true;
    }

    pub fn due(&self, quarter: u64) -> bool {
        self.pending() && self.last.is_none_or(|t| quarter < t || quarter - t >= 3)
    }

    /// Consume only on admission to the streaming budget, before preparing
    /// geometry. A new observation during upload must schedule another pass.
    pub fn begin(&mut self, quarter: u64) {
        if self.pending {
            self.pending = false;
            self.last = Some(quarter);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_prioritizes_travel_without_starving_the_door_or_local_area() {
        for speed in [-23., 23.] {
            let view = Forecast::new([0., 0.], [speed, 0.], 0.75, f64::from(HALF));
            let mut work = [(1, 0), (0, 1), (0, 0), (-1, 0)].map(|r| Demand::new(view, (0, 0), r));
            work.sort_unstable_by(Demand::priority);
            assert_eq!(work[0].room, (0, 0));
            assert_eq!(work[1].room, (speed.signum() as i32, 0));
            assert!(work[1].ahead < work[1].now);
        }
    }

    #[test]
    fn recent_meshes_share_a_byte_budget_and_cannot_pin_evicted_detail() {
        let mut cache = MeshCache::new(10);
        let a = cache.remember(&Arc::new(1), 6);
        let b = cache.remember(&Arc::new([2_u8; 4]), 4);
        assert_eq!(a.upgrade().as_deref(), Some(&1));
        assert!(cache.remember(&Arc::new(3), 11).upgrade().is_none());
        assert!(a.upgrade().is_some());
        let shown = b.upgrade().unwrap();
        let c = cache.remember(&Arc::new(4), 8);
        assert!(a.upgrade().is_none());
        assert!(b.upgrade().is_some());
        drop(shown);
        assert!(b.upgrade().is_none());
        assert!(c.upgrade().is_some());
    }

    #[test]
    fn a_room_is_whole_when_it_is_built_and_out_of_sight_before_it_goes() {
        let window = f64::from(RANGE) * 2. * f64::from(game_sim::arena::HALF);
        for retire in [HABITAT_REACH, CITY_REACH].map(|reach| reach + 14.) {
            assert_eq!(kept(retire, retire), 0.);
            assert_eq!(kept(window, retire), 0.);
            let seen: Vec<_> = (0..100).map(|m| kept(m.into(), retire)).collect();
            assert!(seen.is_sorted_by(|near, far| near >= far));
        }
        assert_eq!(kept(HABITAT_REACH + 5., HABITAT_REACH + 14.), 1.);
    }

    #[test]
    fn the_city_skyline_survives_handoffs_without_exposing_missing_water_at_the_edge() {
        assert!(CITY_REACH < f64::from(RANGE) * 2. * f64::from(game_sim::arena::HALF));
        assert_eq!(visibility(Some((0, 0)), 0., 0.), CITY_REACH);
        for i in -2..2 {
            assert_eq!(
                visibility(Some((i, 0)), 20., 1.),
                visibility(Some((i + 1, 0)), -20., 1.)
            );
            assert_eq!(
                visibility(Some((0, i)), 2., 20.),
                visibility(Some((0, i + 1)), 2., -20.)
            );
        }
        assert_eq!(
            visibility(Some((-2, 1)), -20., 0.),
            visibility(None, 20., 0.)
        );
    }

    #[test]
    fn worker_samples_reconstruct_the_same_grid_and_never_cross_worlds() {
        use game_sim::mobpit::{terrain, PitRoomContext};
        let mut cache = TerrainCache::default();
        for (seed, x, y) in [(0x0b1d5eed, 2, -7), (0x0b1d5eed, 6, 8), (3, -71, 42)] {
            let key = (seed, x, y);
            let ground = terrain(&PitRoomContext { seed, x, y });
            assert!(cache.stage(key, ground.heights.clone()));
            assert!(cache.get((seed + 1, x, y)).is_none());
            assert_eq!(cache.get(key), Some(&ground));
            assert!(cache.take((seed + 1, x, y)).is_none());
            assert!(cache.take((seed, y, x)).is_none());
            assert_eq!(cache.take(key).unwrap(), ground);
            assert!(cache.take(key).is_none());
            assert!(!cache.stage(key, vec![]));
            assert!(!cache.stage(key, vec![f32::NAN; ground.heights.len()]));
            for i in 0..=MAX_ROOMS {
                cache.remember((seed, i as i32, y), ground.clone());
            }
            assert_eq!(cache.0.len(), MAX_ROOMS);
            assert!(cache.take((seed, 0, y)).is_none());
            assert_eq!(cache.take((seed, MAX_ROOMS as i32, y)).unwrap(), ground);
        }
    }

    #[test]
    fn a_front_batches_understory_work_and_flushes_the_final_scar() {
        let mut cover = CoverRefresh::default();
        cover.begin(10); // ordinary LOD work before ignition
        assert!(!cover.due(10));
        cover.dirty();
        assert!(cover.due(10));
        assert!(cover.due(11)); // previous frame's budget was full
        cover.begin(11);
        cover.dirty(); // changed again during the upload
        assert!(!cover.due(12));
        assert!(!cover.due(13));
        assert!(cover.due(14)); // no further observations
        cover.begin(14);
        assert!(!cover.due(20));
        cover.dirty();
        assert!(cover.due(21));
        cover.begin(21);
        cover.dirty();
        assert!(cover.due(2)); // world clock correction
    }

    #[test]
    fn new_resident_bounds_share_a_frame_and_large_parts_still_progress() {
        let mut budget = SkinBudget::default();
        assert!(budget.admit(5_000));
        assert!(!budget.admit(4_000));
        assert!(budget.admit(3_000));
        assert!(!budget.admit(1));
        let mut next = SkinBudget::default();
        assert!(next.admit(12_000));
        assert!(!next.admit(1));
    }

    #[test]
    fn distant_uploads_share_the_budget_but_the_near_field_stays_complete() {
        for cold in [false, true] {
            let mut frame = StreamBudget { cold, busy: false };
            assert!(frame.admit(false), "shore");
            assert_eq!(frame.admit(false), cold, "distant stonework");
            assert!(frame.admit(true), "nearby gate");
            assert_eq!(frame.admit(false), cold, "distant foliage");
        }
    }

    #[test]
    fn reef_detail_prepares_on_spare_frames_and_preserves_close_spawn() {
        let mut cold = StreamBudget {
            cold: true,
            busy: false,
        };
        assert!(!cold.admit_reef_detail(20., false));
        assert!(!cold.busy);
        assert!(cold.admit_reef_detail(0., true));
        let mut frame = StreamBudget {
            cold: false,
            busy: false,
        };
        assert!(!frame.admit_reef_detail(32., false));
        assert!(!frame.busy);
        assert!(frame.admit_reef_detail(20., false));
        assert!(!frame.admit_reef_detail(24., false));
        assert!(frame.admit_reef_detail(8., true));
    }

    #[test]
    fn a_new_world_or_distant_warp_has_the_whole_window_before_drawing() {
        let spawn = RoomWindow::plan(None, (1, -2, -3), |_| false);
        for (old, next) in [
            (None, (1, -2, -3)),
            (Some((1, -2, -3)), (2, -2, -3)),
            (Some((1, -2, -3)), (1, 102, -93)),
        ] {
            let plan = RoomWindow::plan(old, next, |p| spawn.wanted.contains(&p));
            assert!(plan.pending.is_empty());
            assert_eq!(plan.immediate.len(), 25);
            assert_eq!(
                plan.immediate.into_iter().collect::<HashSet<_>>(),
                plan.wanted
            );
        }
    }

    #[test]
    fn only_the_far_side_streams_and_a_reversal_cancels_the_unseen_row() {
        use game_sim::mobpit::ROOM_SIZE;
        let start = (5, -11, -12);
        let initial = RoomWindow::plan(None, start, |_| false);
        for (dx, dy) in [(1, 0), (-1, 0), (0, -1), (0, 1), (-1, 1)] {
            let next = (5, start.1 + dx, start.2 + dy);
            let mut plan = RoomWindow::plan(Some(start), next, |p| initial.wanted.contains(&p));
            assert_eq!(plan.pending.len(), if dx * dy == 0 { 5 } else { 9 });
            assert!(plan.immediate.is_empty());
            let mut active = &initial.wanted & &plan.wanted;
            while let Some((a, b)) = plan.pending.pop() {
                let gap = |v: i32, step: i32| ((v as f32 - 0.5 * step as f32).abs() - 0.5).max(0.);
                // Allow a 21 m margin beyond the 49 m habitat fog cutoff.
                assert!(gap(a - start.1, dx).hypot(gap(b - start.2, dy)) * ROOM_SIZE > 70.);
                active.insert((a, b));
                let back = RoomWindow::plan(Some(next), start, |p| active.contains(&p));
                assert_eq!(back.wanted, initial.wanted);
                assert!(back.immediate.is_empty());
                assert!(back
                    .pending
                    .iter()
                    .all(|p| !active.contains(p) && initial.wanted.contains(p)));
                assert_eq!(
                    back.pending.len(),
                    initial.wanted.difference(&active).count()
                );
            }
            assert_eq!(active, plan.wanted);
        }
    }

    #[test]
    fn a_forwarded_handoff_finishes_any_missing_nearby_rooms_immediately() {
        let first = RoomWindow::plan(None, (6, 0, 0), |_| false);
        let second = RoomWindow::plan(Some((6, 0, 0)), (6, 1, 0), |p| first.wanted.contains(&p));
        let active = &first.wanted & &second.wanted;
        let third = RoomWindow::plan(Some((6, 1, 0)), (6, 2, 0), |p| active.contains(&p));
        assert_eq!(third.immediate.len(), 5);
        assert!(third.immediate.iter().all(|&(x, _)| x == 3));
        assert_eq!(third.pending.len(), 5);
        assert!(third.pending.iter().all(|&(x, _)| x == 4));
    }
}
