//! Every room simulates up to two metres beyond its nominal boundaries.
//! Keep a one-plate halo around the physical 8×8 field. Only the owner
//! publishes that plate to the renderer. Colocated authorities can apply
//! the same fracture immediately, before or after a handoff.
use super::*;

const INNER: usize = living::ICE_RES * living::ICE_RES;

impl Landscape {
    pub(super) fn fractured(&self, point: [f32; 2]) -> bool {
        let (owner, local) = living::water_owner(&self.context, point);
        Plate::at(owner, local)
            .slot((self.context.x, self.context.y))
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
        let Some(slot) = plate.slot((self.context.x, self.context.y)) else {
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
                    || plate.slot((dest.x, dest.y)).is_none()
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

    /// The signed doorway payload includes only open plates shared by
    /// the source and the receiving survey. No extra bytes on normal
    /// dry doorways and no dependency on the asynchronous watch read.
    pub(in super::super) fn carried_fractures(&self, destination: (i32, i32)) -> Vec<Fracture> {
        let room = (self.context.x, self.context.y);
        let mut out = Vec::new();
        if self.thaw.iter().all(|&until| until <= self.second) {
            return out;
        }
        for x in room.0 - 1..=room.0 + 1 {
            for y in room.1 - 1..=room.1 + 1 {
                for cell in 0..INNER as u8 {
                    let plate = Plate { x, y, cell };
                    if let Some(slot) = plate.slot(room) {
                        if self.thaw[slot] > self.second && plate.slot(destination).is_some() {
                            out.push(Fracture {
                                plate,
                                until: self.thaw[slot],
                            });
                        }
                    }
                }
            }
        }
        out
    }

    pub(in super::super) fn apply_carried_fractures(
        &mut self,
        from: &str,
        fractures: Vec<Fracture>,
    ) {
        let sender = ZoneSender {
            zone: from.to_owned(),
            principal: None,
        };
        for f in fractures.into_iter().take(2 * (living::ICE_RES + 2)) {
            self.receive_fracture(&sender, f.plate.x, f.plate.y, f.plate.cell, f.until);
        }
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
            || plate.slot((source.x, source.y)).is_none()
        {
            return;
        }
        if let Some(slot) = plate.slot((self.context.x, self.context.y)) {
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
                        if let Some(slot) = plate.slot((room.x, room.y)) {
                            hits[slot] += 1;
                        }
                    }
                }
            }
            assert_eq!(hits, [1; PLATES]);
        }
    }
}
