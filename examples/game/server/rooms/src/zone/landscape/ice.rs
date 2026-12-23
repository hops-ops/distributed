//! Every room simulates up to two metres beyond its nominal boundaries.
//! Keep a one-plate halo around the physical 8×8 field. Only the owner
//! publishes that plate to the renderer. Colocated authorities can apply
//! the same fracture immediately, before or after a handoff.
use super::*;

const N: usize = living::ICE_RES;
const INNER: usize = N * N;
pub(super) const PLATES: usize = (N + 2) * (N + 2);

#[derive(Clone, Copy)]
pub(super) struct Plate {
    x: i32,
    y: i32,
    cell: u8,
}

impl Plate {
    pub(super) fn at(owner: PitRoomContext, local: [f32; 2]) -> Self {
        Self {
            x: owner.x,
            y: owner.y,
            cell: living::ice_cell(local) as u8,
        }
    }

    /// Interior indices deliberately don't change. Two complete outside
    /// rows (including corners), then the west and east columns follow.
    pub(super) fn slot(self, room: PitRoomContext) -> Option<usize> {
        let cell = usize::from(self.cell);
        if cell >= INNER
            || self.x.unsigned_abs().max(self.y.unsigned_abs()) > rooms::MAX_ROOM as u32
        {
            return None;
        }
        let n = N as i32;
        let i = (self.x - room.x) * n + (cell % N) as i32;
        let j = (self.y - room.y) * n + (cell / N) as i32;
        if !(-1..=n).contains(&i) || !(-1..=n).contains(&j) {
            return None;
        }
        Some(if j == -1 || j == n {
            INNER + usize::from(j == n) * (N + 2) + (i + 1) as usize
        } else if i == -1 || i == n {
            INNER + 2 * (N + 2) + usize::from(i == n) * N + j as usize
        } else {
            cell
        })
    }
}

impl Landscape {
    pub(super) fn fractured(&self, point: [f32; 2]) -> bool {
        let (owner, local) = living::water_owner(&self.context, point);
        Plate::at(owner, local)
            .slot(self.context)
            .is_some_and(|i| self.thaw[i] > self.second)
    }

    pub(super) fn open_plate(&mut self, slot: usize, until: u32) {
        if until <= self.second {
            return;
        }
        self.thaw[slot] = self.thaw[slot].max(until.min(self.second.saturating_add(CRACK_SECONDS)));
        self.loads[slot] = 0.;
        if slot < INNER {
            self.cracks |= 1u64 << slot;
        }
    }

    /// At most three receivers for a corner. A crossing dash can originate
    /// from the overlap itself, in which case one receiver is the owner.
    pub(in super::super) fn fracture_notices(&self, state: MoveState) -> Vec<(String, PitMessage)> {
        let (owner, local) = living::water_owner(&self.context, [state.x, state.y]);
        let plate = Plate::at(owner, local);
        let mut out = Vec::new();
        let Some(slot) = plate.slot(self.context) else {
            return out;
        };
        let until = self.thaw[slot];
        if until <= self.second {
            return out;
        }
        for dx in -1..=1 {
            for dy in -1..=1 {
                let dest = PitRoomContext {
                    x: owner.x + dx,
                    y: owner.y + dy,
                    ..owner
                };
                if (dest.x, dest.y) == (self.context.x, self.context.y)
                    || dest.x.abs().max(dest.y.abs()) > rooms::MAX_ROOM
                    || plate.slot(dest).is_none()
                {
                    continue;
                }
                out.push((
                    room_zone((dest.x, dest.y)),
                    PitMessage::IceFracture {
                        x: owner.x,
                        y: owner.y,
                        cell: plate.cell,
                        until,
                    },
                ));
            }
        }
        out
    }

    pub(in super::super) fn receive_fracture(
        &mut self,
        from: &ZoneSender,
        x: i32,
        y: i32,
        cell: u8,
        until: u32,
    ) {
        let Some((sx, sy)) = parse_room(&from.zone) else {
            return;
        };
        let plate = Plate { x, y, cell };
        let source = PitRoomContext {
            x: sx,
            y: sy,
            ..self.context
        };
        // Accept only a physical plate in both surveys. Never forward a
        // received message or extend its lifetime on redelivery.
        if (sx, sy) == (self.context.x, self.context.y)
            || until.saturating_sub(self.second) > CRACK_SECONDS
            || plate.slot(source).is_none()
        {
            return;
        }
        if let Some(slot) = plate.slot(self.context) {
            self.open_plate(slot, until);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_slot_for_each_physical_plate_across_all_eight_neighbours() {
        for (x, y) in [(-1, 0), (0, -1), (-999999, 999999)] {
            let room = PitRoomContext { x, y, seed: 0 };
            let mut hits = [0; PLATES];
            for x in x - 1..=x + 1 {
                for y in y - 1..=y + 1 {
                    for cell in 0..INNER as u8 {
                        let plate = Plate { x, y, cell };
                        if let Some(slot) = plate.slot(room) {
                            hits[slot] += 1;
                        }
                    }
                }
            }
            assert_eq!(hits, [1; PLATES]);
        }
    }
}
