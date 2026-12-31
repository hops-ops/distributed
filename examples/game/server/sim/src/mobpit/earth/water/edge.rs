//! The movement survey overlaps the neighbouring room by two metres.
//! Store liquid only on posts whose coordinates belong to this room,
//! [-20,20). A face has one lane per half-metre, shared by both rooms.
//! A lane carries cumulative volume each way. One small payment can be
//! outstanding, so sleeping, duplicated and late peers cannot mint water.
use super::*;
use std::collections::BTreeMap;

const OFFSET: usize = (PASSAGE / TERRAIN_CELL) as usize;
const WIDTH: usize = SIDE - 2 * OFFSET - 1;
const CREDIT: i16 = 52;
// A room corner touches two faces. Each may have one payment in transit.
pub(super) const MAX_PRESSURE: i16 = 2 * CREDIT;

pub(super) fn owned(i: usize) -> bool {
    let area = OFFSET..OFFSET + WIDTH;
    area.contains(&(i % SIDE)) && area.contains(&(i / SIDE))
}

pub(super) fn at_boundary(i: usize) -> bool {
    [i % SIDE, i / SIDE]
        .into_iter()
        .any(|x| x == OFFSET || x == OFFSET + WIDTH - 1)
}

fn posts(id: usize) -> (usize, usize) {
    let side = id / WIDTH;
    let across = id % WIDTH + OFFSET;
    let (near, far) = if side & 1 == 0 {
        (OFFSET + WIDTH - 1, OFFSET + WIDTH)
    } else {
        (OFFSET, OFFSET - 1)
    };
    let index = |v| {
        if side < 2 {
            v + across * SIDE
        } else {
            across + v * SIDE
        }
    };
    (index(near), index(far))
}

fn matches_space(rock: Rock, space: FlowSpace, share: &Share) -> bool {
    // A stale cut in open terrain may still exchange over the higher
    // surveyed bank. With a retained slab, the offered floor and surface
    // must occupy this same vertical opening.
    !rock.solid()
        || (space.contains(bed_probe(share.bed))
            && wet_head(share.head).is_none_or(|h| space.contains(h)))
}

/// One offer on a live zone link. Head uses the same millimetres and
/// dry sentinel as the client. Counts are quarter-litres since creation.
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct Share {
    pub lane: u8,
    pub head: i16,
    /// The occupied floor identifies the void even at a dry front.
    pub bed: i16,
    /// A full void cannot accept another payment, although an older
    /// payment already in flight must still be credited.
    pub full: bool,
    pub sent: u64,
    pub accepted: u64,
    /// Regional stage sample time when this finite basin first opened.
    /// Zero means the basin is replenished or the original time is unknown.
    pub opened_ms: u64,
}

#[derive(Default)]
struct Lane {
    cell: Option<usize>,
    bank: i16,
    sent: u64,
    accepted: u64,
    opened_ms: u64,
    waiting: bool,
    // A fresh peer reading grants at most one outward flow step.
    peer: Option<i16>,
    peer_full: bool,
    peer_bed: Option<i16>,
    own_bed: Option<i16>,
    seen: Option<u64>,
    sample: bool,
    last: Option<(u64, Share)>,
}

impl Lane {
    fn disconnect(&mut self) {
        self.cell = None;
        self.peer = None;
        self.peer_bed = None;
        self.own_bed = None;
        self.peer_full = false;
        self.sample = false;
        self.last = None;
    }
}

pub(super) fn eligible(
    cuts: &Excavation,
    original: &[f32],
    spaces: &[FlowSpace],
    own: usize,
    peer: usize,
    source: impl Fn(usize) -> bool,
) -> bool {
    original[own] >= drainage::REEF_FLOOR
        && original[peer] >= drainage::REEF_FLOOR
        && spaces[own].bed < DryCuts::HIGH
        && spaces[peer].bed < DryCuts::HIGH
        && (cuts.depth(peer) != 0. || !source(peer))
        && spaces[own].connected(spaces[peer])
}

#[derive(Default)]
pub(super) struct Exchange(BTreeMap<usize, Lane>);

impl Exchange {
    pub(super) fn active(&self) -> bool {
        self.0.values().any(|lane| lane.cell.is_some())
    }

    pub(super) fn has_ledger(&self) -> bool {
        !self.0.is_empty()
    }

    // Eligibility is derived from the current geometry, including after
    // restore. Saved counters do not have to encode a transient open flag.
    pub(super) fn seeds<'a>(
        &'a self,
        eligible: impl Fn(usize, usize) -> bool + 'a,
    ) -> impl Iterator<Item = (usize, u64)> + 'a {
        self.0.iter().filter_map(move |(&id, gate)| {
            let (own, peer) = posts(id);
            eligible(own, peer).then_some((own, gate.opened_ms))
        })
    }

    pub(super) fn space_hints(&self, hints: &mut [Option<i16>]) {
        for (&id, lane) in &self.0 {
            let (own, peer) = posts(id);
            if let Some(bed) = lane.own_bed {
                hints[own].get_or_insert(bed);
            }
            if let Some(bed) = lane.peer_bed {
                hints[peer].get_or_insert(bed);
            }
        }
    }

    pub(super) fn bind(
        &mut self,
        slot: &[usize],
        (cuts, original, spaces): (&Excavation, &[f32], &[FlowSpace]),
        saved: &Pools,
        source: impl Fn(usize) -> bool,
        activation: impl Fn(usize) -> u64,
    ) {
        for id in 0..4 * WIDTH {
            let (i, j) = posts(id);
            let cell = slot[i];
            if cell == usize::MAX || !eligible(cuts, original, spaces, i, j, &source) {
                // The other room may merge soil deltas and never observe
                // this closure. Keep both cumulative counters forever.
                if let Some(gate) = self.0.get_mut(&id) {
                    gate.disconnect();
                }
                continue;
            }
            let opened_ms = activation(i);
            let gate = self.0.entry(id).or_insert_with(|| Lane {
                opened_ms,
                ..Default::default()
            });
            // A recut keeps the activation date of an existing finite
            // connection, unless a flowing source now replenishes it.
            if opened_ms == 0 {
                gate.opened_ms = 0;
            }
            gate.cell = Some(cell);
            gate.own_bed = Some(mm(spaces[i].bed));
            gate.bank = mm(spaces[j].bed);
            if saved.get(j) != NATURAL {
                gate.peer = Some(saved.get(j));
            }
        }
    }

    pub(super) fn mirror(&self, levels: &mut [i16]) {
        for (&id, gate) in &self.0 {
            if let (Some(_), Some(h)) = (gate.cell, gate.peer) {
                levels[posts(id).1] = h;
            }
        }
    }

    // Never forward water received on another lane during this step.
    pub(super) fn drain(&mut self, cells: &mut [Cell], available: &mut [i16]) -> bool {
        let mut changed = false;
        for gate in self.0.values_mut() {
            if !std::mem::take(&mut gate.sample) || gate.waiting || gate.peer_full {
                continue;
            }
            let (Some(cell), Some(remote)) = (gate.cell, gate.peer) else {
                continue;
            };
            let c = &mut cells[cell];
            let diff = c.head() - remote.max(gate.bank);
            let out = &mut available[cell];
            if diff < 2 || *out <= 0 {
                continue;
            }
            let flux = (diff / 4).clamp(1, CREDIT).min(*out);
            c.depth -= flux;
            *out -= flux;
            gate.sent += flux as u64;
            gate.waiting = true;
            changed = true;
        }
        changed
    }
}

impl Runoff {
    /// Persist both counters and the original activation time alongside
    /// the water. A restored lane waits for a fresh acknowledgement before
    /// it sends more.
    pub fn counters(&self) -> Vec<[u64; 4]> {
        self.exchange
            .0
            .iter()
            .map(|(&i, g)| [i as u64, g.sent, g.accepted, g.opened_ms])
            .collect()
    }

    pub(super) fn load_counters(&mut self, saved: &[[u64; 4]]) {
        self.exchange.0.clear();
        for &[id, sent, accepted, opened_ms] in saved {
            if id < (WIDTH * 4) as u64 {
                self.exchange.0.insert(
                    id as usize,
                    Lane {
                        sent,
                        accepted,
                        opened_ms,
                        waiting: sent != 0,
                        ..Default::default()
                    },
                );
            }
        }
    }

    /// The prompt route only addresses running neighbours. Heartbeats
    /// let a newly awake room discover a settling basin without waking
    /// more rooms. An unchanged face is silent between heartbeats.
    pub fn offers(&mut self, now: u64) -> Vec<((i32, i32), Vec<Share>)> {
        if !self.exchange.active() {
            return Vec::new();
        }
        let mut sides = [const { Vec::new() }; 4];
        for (&id, g) in &mut self.exchange.0 {
            let Some(cell) = g.cell else { continue };
            let s = Share {
                lane: (id % WIDTH) as u8,
                head: self.cells[cell].level(),
                bed: self.cells[cell].bed,
                full: self.cells[cell].room() == 0,
                sent: g.sent,
                accepted: g.accepted,
                opened_ms: g.opened_ms,
            };
            let retry = if g.waiting { 900 } else { 4000 };
            if g.last
                .as_ref()
                .is_some_and(|(t, last)| now.saturating_sub(*t) < retry && *last == s)
            {
                continue;
            }
            g.last = Some((now, s.clone()));
            sides[id / WIDTH].push(s);
        }
        DOORWAYS
            .into_iter()
            .zip(sides)
            .filter_map(|((_, step), items)| (!items.is_empty()).then_some((step, items)))
            .collect()
    }

    /// A pond may continue into unedited terrain. Open that part of the
    /// natural basin lazily when the first neighbouring report arrives.
    pub fn receive(
        &mut self,
        room: &mut RoomMovement,
        step: (i32, i32),
        sent: u64,
        shares: &[Share],
        level: impl Fn([f32; 2]) -> f32,
    ) -> bool {
        let Some(side) = DOORWAYS.iter().position(|&(_, s)| s == step) else {
            return false;
        };
        if shares.is_empty()
            || shares.len() > WIDTH
            || shares.iter().any(|s| {
                usize::from(s.lane) >= WIDTH
                    || !valid_head(s.head)
                    || !(mm(BEDROCK)..=mm(DryCuts::HIGH)).contains(&s.bed)
                    || (s.head != DRY && s.head < s.bed)
            })
            || shares.windows(2).any(|p| p[0].lane >= p[1].lane)
        {
            return false;
        }
        let Some(field) = room.original.as_ref().or_else(|| room.ground.terrain()) else {
            return false;
        };
        let bed = field.samples();
        if bed.len() != POSTS {
            return false;
        }
        let cuts = &room.excavation;
        let ctx = room.context;
        let mut opened = false;
        for share in shares {
            let id = side * WIDTH + usize::from(share.lane);
            if self
                .exchange
                .0
                .get(&id)
                .is_none_or(|lane| lane.cell.is_none())
            {
                let (i, j) = posts(id);
                // The soil notification can be in flight. Wait for the
                // channel to actually exist before accepting a transfer.
                let peer = select_space(
                    bed[j],
                    cuts.depth(j),
                    cuts.gallery.rock(j),
                    Some(bed_probe(share.bed)),
                );
                let own = self.cells.iter().find(|c| c.post == i);
                let own_space = select_space(
                    bed[i],
                    cuts.depth(i),
                    cuts.gallery.rock(i),
                    own.map(|c| bed_probe(c.bed)),
                );
                let own_space = if !own_space.connected(peer) && own.is_none_or(|c| c.depth == 0) {
                    select_space_where(bed[i], cuts.depth(i), cuts.gallery.rock(i), |space| {
                        space.connected(peer)
                    })
                } else {
                    own_space
                };
                if matches_space(cuts.gallery.rock(j), peer, share)
                    && own_space.connected(peer)
                    && own_space.bed < DryCuts::HIGH
                    && peer.bed < DryCuts::HIGH
                    && [i, j].iter().all(|&k| {
                        bed[k] >= drainage::REEF_FLOOR
                            && (cuts.depth(k) > 0. || !through_flow(ctx, k))
                    })
                {
                    let lane = self.exchange.0.entry(id).or_insert_with(|| Lane {
                        opened_ms: share.opened_ms.min(sent),
                        ..Default::default()
                    });
                    lane.own_bed = Some(mm(own_space.bed));
                    lane.peer_bed = Some(share.bed);
                    opened = true;
                }
            }
        }
        if opened {
            self.rebuild(
                cuts,
                bed,
                &Pools::default(),
                level,
                |i| through_flow(ctx, i),
                (ctx, sent),
            );
        }
        let mut changed = opened;
        for s in shares {
            let id = side * WIDTH + usize::from(s.lane);
            let Some(lane) = self.exchange.0.get_mut(&id) else {
                continue;
            };
            let Some(cell) = lane.cell else { continue };
            if lane.seen.is_some_and(|t| sent <= t) {
                continue;
            }
            let (i, j) = posts(id);
            let own = select_space(
                bed[i],
                cuts.depth(i),
                cuts.gallery.rock(i),
                Some(bed_probe(self.cells[cell].bed)),
            );
            let peer = select_space(
                bed[j],
                cuts.depth(j),
                cuts.gallery.rock(j),
                Some(bed_probe(s.bed)),
            );
            if !matches_space(cuts.gallery.rock(j), peer, s) || !own.connected(peer) {
                // The peer's floor may have changed before its soil delta.
                // Reopen on a matching report, retaining the same ledger.
                lane.disconnect();
                changed = true;
                continue;
            }
            let Some(received) = s
                .sent
                .checked_sub(lane.accepted)
                .filter(|&n| n <= CREDIT as u64)
            else {
                continue;
            };
            if s.accepted > lane.sent {
                continue;
            }
            let c = &mut self.cells[cell];
            changed |= received > 0 || lane.peer != Some(s.head);
            c.depth += received as i16;
            lane.accepted = s.sent;
            lane.waiting = lane.sent != s.accepted;
            lane.peer = Some(s.head);
            lane.peer_bed = Some(s.bed);
            lane.bank = mm(peer.bed);
            lane.peer_full = s.full;
            lane.seen = Some(sent);
            lane.sample = true;
            self.moving = true;
        }
        if changed {
            self.publish(&mut room.dry);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(top: u8) -> Rock {
        Rock {
            slabs: (1u128 << 30) - (1u128 << top),
            lined: true,
        }
    }

    fn passage(ctx: PitRoomContext, id: usize) -> RoomMovement {
        let (own, peer) = posts(id);
        let original = vec![0.; POSTS];
        let mut room = RoomMovement::new(ctx);
        room.original = Some(Heightfield::from_samples(
            [-22., -22.],
            TERRAIN_CELL,
            SIDE,
            SIDE,
            original.clone(),
        ));
        room.excavation.empty = vec![0; POSTS];
        for i in [own, peer] {
            room.excavation.empty[i] = 50;
            room.excavation.gallery.set(i, cap(2));
        }
        room.dry = DryCuts::survey(&room.excavation, &original);
        room
    }

    fn packet(post: usize, head: i16) -> Vec<u8> {
        let mut levels = vec![NATURAL; POSTS];
        levels[post] = head;
        Pools(Some(levels.into())).pack()
    }

    #[test]
    fn a_disconnected_lane_reuses_its_ledger_after_a_peer_coalesces_the_erosion() {
        let lane = WIDTH / 2;
        let west_id = lane;
        let east_id = WIDTH + lane;
        let (west_own, west_peer) = posts(west_id);
        let (east_own, _) = posts(east_id);
        let ctx = PitRoomContext {
            x: 3,
            y: 0,
            seed: DEFAULT_SEED,
        };
        let mut west = passage(ctx, west_id);
        let mut east = passage(PitRoomContext { x: 4, ..ctx }, east_id);
        let stage = |_| -0.48;
        let mut a = Runoff::default();
        let mut b = Runoff::default();
        // A payment of 52 is outstanding in each direction after several
        // completed payments. The receiving side's accepted counter must
        // survive even if the neighbouring room misses an intermediate cut.
        let west_ledger = [[west_id as u64, 156, 104, 0]];
        let east_ledger = [[east_id as u64, 156, 104, 0]];
        a.restore(&mut west, &packet(west_own, -4000), &west_ledger, stage);
        b.restore(&mut east, &packet(east_own, DRY), &east_ledger, stage);
        assert!(a.exchange.active() && b.exchange.active());

        // West sees the cap top eroded below HIGH while east is asleep.
        // With no peer head yet in this restored observation, the halo
        // selects the upper space, which is disconnected from the lower one.
        west.excavation.gallery.set(west_peer, cap(5));
        let mut closed = Runoff::default();
        closed.restore(&mut west, a.packet(), &a.counters(), stage);
        assert!(!closed.exchange.active());
        assert!(closed.offers(100).is_empty());
        assert_eq!(closed.counters(), west_ledger);
        assert_eq!(closed.cells[0].depth, 1000);

        // Reopen the passage. East sees only the final, removed cap.
        west.excavation.gallery.set(west_peer, Rock::default());
        east.excavation.gallery.set(east_own, Rock::default());
        closed.recut(&mut west, stage);
        b.recut(&mut east, stage);
        assert!(closed.exchange.active() && b.exchange.active());
        let from_west = closed.offers(1000).pop().unwrap().1;
        let from_east = b.offers(1000).pop().unwrap().1;
        assert_eq!(from_west[0].sent, 156);
        assert_eq!(from_east[0].sent, 156);
        assert!(closed.receive(&mut west, (1, 0), 1000, &from_east, stage));
        assert!(b.receive(&mut east, (-1, 0), 1000, &from_west, stage));
        assert!(!closed.receive(&mut west, (1, 0), 1000, &from_east, stage));
        assert!(!b.receive(&mut east, (-1, 0), 1000, &from_west, stage));
        assert_eq!(closed.cells[0].depth, 1052);
        assert_eq!(b.cells[0].depth, 52);
        assert_eq!(closed.counters()[0][2], 156);
        assert_eq!(b.counters()[0][2], 156);

        let ack_west = closed.offers(1100).pop().unwrap().1;
        let ack_east = b.offers(1100).pop().unwrap().1;
        closed.receive(&mut west, (1, 0), 1100, &ack_east, stage);
        b.receive(&mut east, (-1, 0), 1100, &ack_west, stage);
        assert!(closed.advance(&mut west, stage));
        assert!(closed.counters()[0][1] > 156);
        let transit = closed.counters()[0][1] - b.counters()[0][2];
        assert_eq!(
            i64::from(closed.cells[0].depth + b.cells[0].depth) + transit as i64,
            1104
        );
    }

    #[test]
    fn an_existing_lane_retains_its_first_activation_through_recut_and_sleep() {
        let (own, peer) = posts(0);
        let mut original = vec![0.; POSTS];
        original[own] = -1.;
        original[peer] = -1.;
        let cuts = Excavation::default();
        let saved = Pools::default();
        let spaces = (0..POSTS)
            .map(|i| flow_space(&cuts, &original, i))
            .collect::<Vec<_>>();
        let mut slot = vec![usize::MAX; POSTS];
        slot[own] = 0;

        let mut runoff = Runoff::default();
        runoff.exchange.bind(
            &slot,
            (&cuts, &original, &spaces),
            &saved,
            |_| false,
            |_| 1000,
        );
        runoff.exchange.bind(
            &slot,
            (&cuts, &original, &spaces),
            &saved,
            |_| false,
            |_| 2000,
        );
        assert_eq!(runoff.counters(), vec![[0, 0, 0, 1000]]);

        let mut resumed = Runoff::default();
        resumed.load_counters(&runoff.counters());
        resumed.exchange.bind(
            &slot,
            (&cuts, &original, &spaces),
            &saved,
            |_| false,
            |_| 3000,
        );
        assert_eq!(
            resumed.exchange.seeds(|_, _| true).collect::<Vec<_>>(),
            vec![(own, 1000)]
        );

        resumed
            .exchange
            .bind(&slot, (&cuts, &original, &spaces), &saved, |_| false, |_| 0);
        assert_eq!(resumed.counters(), vec![[0, 0, 0, 0]]);
    }
}
