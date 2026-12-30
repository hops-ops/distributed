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

/// One offer on a live zone link. Head uses the same millimetres and
/// dry sentinel as the client. Counts are quarter-litres since creation.
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct Share {
    pub lane: u8,
    pub head: i16,
    pub sent: u64,
    pub accepted: u64,
}

#[derive(Default)]
struct Lane {
    cell: usize,
    bank: i16,
    sent: u64,
    accepted: u64,
    waiting: bool,
    // A fresh peer reading grants at most one outward flow step.
    peer: Option<i16>,
    seen: Option<u64>,
    sample: bool,
    last: Option<(u64, Share)>,
}

#[derive(Default)]
pub(super) struct Exchange(BTreeMap<usize, Lane>);

impl Exchange {
    pub(super) fn active(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn seeds(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.keys().map(|&id| posts(id).0)
    }

    pub(super) fn bind(
        &mut self,
        slot: &[usize],
        cuts: &Excavation,
        original: &[f32],
        saved: &Pools,
        source: impl Fn(usize) -> bool,
    ) {
        self.0.retain(|&id, g| {
            let (own, peer) = posts(id);
            g.cell = slot[own];
            g.cell != usize::MAX
                && original[peer] >= drainage::REEF_FLOOR
                && original[peer] - cuts.depth(peer) < DryCuts::HIGH
                && (cuts.depth(peer) != 0. || !source(peer))
        });
        for id in 0..4 * WIDTH {
            let (i, j) = posts(id);
            let cell = slot[i];
            if cell == usize::MAX || original[j] < drainage::REEF_FLOOR {
                continue;
            }
            let bed = original[j] - cuts.depth(j);
            if bed >= DryCuts::HIGH || (cuts.depth(j) == 0. && source(j)) {
                continue;
            }
            let gate = self.0.entry(id).or_default();
            gate.cell = cell;
            gate.bank = mm(bed);
            if saved.get(j) != NATURAL {
                gate.peer = Some(saved.get(j));
            }
        }
    }

    pub(super) fn mirror(&self, levels: &mut [i16]) {
        for (&id, gate) in &self.0 {
            if let Some(h) = gate.peer {
                levels[posts(id).1] = h;
            }
        }
    }

    // Never forward water received on another lane during this step.
    pub(super) fn drain(&mut self, cells: &mut [Cell], available: &mut [i16]) -> bool {
        let mut changed = false;
        for gate in self.0.values_mut() {
            if !std::mem::take(&mut gate.sample) || gate.waiting {
                continue;
            }
            let Some(remote) = gate.peer else { continue };
            let c = &mut cells[gate.cell];
            let diff = c.head() - remote.max(gate.bank);
            let out = &mut available[gate.cell];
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
    /// Persist both counters alongside the water. A restored lane waits
    /// for a fresh acknowledgement before it sends more.
    pub fn counters(&self) -> Vec<[u64; 3]> {
        self.exchange
            .0
            .iter()
            .map(|(&i, g)| [i as u64, g.sent, g.accepted])
            .collect()
    }

    pub(super) fn load_counters(&mut self, saved: &[[u64; 3]]) {
        self.exchange.0.clear();
        for &[id, sent, accepted] in saved {
            if id < (WIDTH * 4) as u64 {
                self.exchange.0.insert(
                    id as usize,
                    Lane {
                        sent,
                        accepted,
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
            let s = Share {
                lane: (id % WIDTH) as u8,
                head: self.cells[g.cell].level(),
                sent: g.sent,
                accepted: g.accepted,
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
            || shares
                .iter()
                .any(|s| usize::from(s.lane) >= WIDTH || !valid_head(s.head))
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
            if !self.exchange.0.contains_key(&id) {
                let (i, j) = posts(id);
                // The soil notification can be in flight. Wait for the
                // channel to actually exist before accepting a transfer.
                if [i, j].iter().all(|&k| {
                    bed[k] >= drainage::REEF_FLOOR
                        && bed[k] - cuts.depth(k) < DryCuts::HIGH
                        && (cuts.depth(k) > 0. || !through_flow(ctx, k))
                }) {
                    self.exchange.0.insert(id, Lane::default());
                    opened = true;
                }
            }
        }
        if opened {
            self.rebuild(cuts, bed, &Pools::default(), level, |i| {
                through_flow(ctx, i)
            });
        }
        let mut changed = opened;
        for s in shares {
            let id = side * WIDTH + usize::from(s.lane);
            let Some(lane) = self.exchange.0.get_mut(&id) else {
                continue;
            };
            if lane.seen.is_some_and(|t| sent <= t) {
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
            let c = &mut self.cells[lane.cell];
            changed |= received > 0 || lane.peer != Some(s.head);
            c.depth += received as i16;
            lane.accepted = s.sent;
            lane.waiting = lane.sent != s.accepted;
            lane.peer = Some(s.head);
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
