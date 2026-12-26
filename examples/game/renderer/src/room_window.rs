//! Keep the full gameplay neighbourhood ready on a handoff. A newly
//! exposed outer row starts two room widths from the crossing. It can be
//! meshed incrementally without delaying the local step, camera or wake.
use std::collections::HashSet;

type Address = (i32, i32);
type Focus = (u32, i32, i32);

const RANGE: i32 = 2;
pub(crate) const MAX_ROOMS: usize = (2 * RANGE as usize + 1).pow(2);

pub(crate) struct RoomWindow {
    pub wanted: HashSet<Address>,
    pub immediate: Vec<Address>,
    // Sorted furthest first so the next build comes off the end.
    pub pending: Vec<Address>,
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
    pub fn dirty(&mut self) {
        self.pending = true;
    }

    pub fn due(&self, quarter: u64) -> bool {
        self.pending && self.last.is_none_or(|t| quarter < t || quarter - t >= 3)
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
