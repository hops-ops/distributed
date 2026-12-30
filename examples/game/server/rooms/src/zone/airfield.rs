//! One room owns the fleet. An empty aircraft is a global entity. With a
//! pilot it rides on that player's predicted transform, so a rebased camera
//! cannot lag a second, interpolated copy of its own aircraft.
use super::*;
use rooms::airfield::{self as sim, islands, Change, Phase, Stand, COUNT, HOME};

const STAND_BASE: u32 = 920;
pub(super) const RADIUS: f32 = sim::PASSAGE + sim::LIMIT * 3.;

#[derive(Debug, Clone, PartialEq, Replicated, Serialize, Deserialize)]
#[replicated(kind = "aircraft", id = 10, global)]
pub struct AircraftView {
    pub slot: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub heading: f32,
}

impl From<Stand> for AircraftView {
    fn from(v: Stand) -> Self {
        Self {
            slot: v.slot,
            x: v.x,
            y: v.y,
            z: v.z,
            heading: v.heading,
        }
    }
}

pub(super) struct Fleet([Stand; COUNT]);

impl Default for Fleet {
    fn default() -> Self {
        Self(HOME)
    }
}

impl Fleet {
    pub(super) fn replicate(&self, out: &mut WorldView) {
        for &s in &self.0 {
            if !s.occupied {
                out.add(STAND_BASE + u32::from(s.slot), &AircraftView::from(s));
            }
        }
    }

    pub(super) fn command(&mut self, seed: u32, player: &mut Player, input: PitInput) {
        let p = &mut player.pilot;
        let s = &mut player.state;
        // The input queue is consumed in player id order. Committing each
        // claim here makes it visible to every later input in this tick.
        match sim::step(seed, &self.0, s, p, input) {
            Some(Change::Park(v)) => {
                self.0[usize::from(v.slot - 1)] = v;
                // The last climbing pose is looking back at the door.
                let (sin, cos) = sim::direction(v.heading);
                player.face = cos.atan2(-sin);
            }
            Some(Change::Recover(slot)) => self.recover(slot),
            Some(Change::Claim(_)) | None => {}
        }
        if let Some(v) = p.vehicle(*s) {
            self.0[usize::from(v.slot - 1)] = v;
            player.face = p.yaw;
        } else if input.aims() && input.yaw.is_finite() {
            player.face = input.yaw;
        } else if input.mx != 0 || input.my != 0 {
            player.face = f32::from(input.my).atan2(f32::from(input.mx));
        }
    }

    fn recover(&mut self, slot: u8) {
        let i = usize::from(slot - 1);
        // Another pilot may have parked in this aircraft's original bay.
        // Recovery pads south of the strip are on the level terrace and
        // can never block a departure down the centreline. Space the
        // pads strictly more than twice the clearance apart so even
        // a tail parked midway between pads can exclude at most one.
        let alternate = [48., 80., 112., 144.].map(|x| Stand {
            x,
            y: -18.,
            heading: 0.,
            ..HOME[i]
        });
        self.0[i] = std::iter::once(HOME[i])
            .chain(alternate)
            .find(|a| {
                self.0
                    .iter()
                    .all(|b| b.slot == slot || b.z > 5. || (a.x - b.x).hypot(a.y - b.y) > 13.)
            })
            .expect("four disjoint recovery bays and three other aircraft");
    }

    /// The ground crew can ferry a spare back between sessions. Leave
    /// every tail exactly where it was parked while anyone is in the room.
    pub(super) fn prepare_apron(&mut self) {
        for i in [2, 3] {
            if self
                .0
                .iter()
                .all(|v| sim::kind(v.slot) != sim::kind(HOME[i].slot) || v.x.hypot(v.y) > 155.)
            {
                self.recover(HOME[i].slot);
            }
        }
    }

    /// Rejoining within grace retains the pilot. Once a slot is actually
    /// released, leave a landed craft at the stop or recover it to its bay.
    pub(super) fn release(&mut self, player: &Player) {
        if let Some(v) = player.pilot.vehicle(player.state) {
            if player.state.grounded()
                && player.pilot.phase != Phase::Wreck
                && sim::speed(player.state) < 0.5
            {
                self.0[usize::from(v.slot - 1)] = Stand {
                    occupied: false,
                    ..v
                };
            } else {
                self.recover(v.slot);
            }
        }
    }

    pub(super) fn save(&self, players: &BTreeMap<PlayerId, Player>) -> Vec<AircraftView> {
        let mut snapshot = Self(self.0);
        for p in players.values() {
            snapshot.release(p);
        }
        snapshot.0.map(Into::into).into()
    }

    pub(super) fn restore(&mut self, seed: u32, stands: Vec<AircraftView>) {
        for v in stands {
            if !(1..=COUNT as u8).contains(&v.slot)
                || !v.heading.is_finite()
                || v.heading.abs() > std::f32::consts::PI + 0.0001
                || !self.landable(seed, v.x, v.y)
            {
                continue;
            }
            self.0[usize::from(v.slot - 1)] = Stand {
                slot: v.slot,
                x: v.x,
                y: v.y,
                z: islands::terrain(seed, v.x, v.y),
                heading: v.heading,
                occupied: false,
            };
        }
    }

    fn landable(&self, seed: u32, x: f32, y: f32) -> bool {
        if !sim::in_chart(x, y) {
            return false;
        }
        let z = islands::terrain(seed, x, y);
        z > islands::SEA + 0.08 && !islands::solid(seed, x, y, z, 0.38)
    }

    pub(super) fn resume(&self, seed: u32, parked: &Parked) -> Option<MoveState> {
        let (x, y) = (parked.x, parked.y);
        if !self.landable(seed, x, y) {
            return None;
        }
        let z = islands::terrain(seed, x, y);
        if self.0.iter().any(|v| v.blocks(x, y, z)) {
            return None;
        }
        // The terminal and both ends of runway 27 share one walkable
        // field. The normal 160 m search misses even a typical rollout.
        // Only extend the search to the paved parts of this field.
        let at_port = |x: f32, y: f32| {
            use islands::west::{COPPERCROSS, TERMINAL};
            (COPPERCROSS[0]..=COPPERCROSS[2]).contains(&x)
                && (COPPERCROSS[1]..=TERMINAL.center[1] - TERMINAL.half[1]).contains(&y)
        };
        // If another pilot took the last available aircraft, return
        // on foot at Kestrel instead of stranding the player.
        if x.hypot(y) > 200.
            && !self.0.iter().any(|v| {
                !v.occupied
                    && ((v.x - x).hypot(v.y - y) < 160.
                        || (at_port(x, y) && at_port(v.x, v.y) && islands::paved(v.x, v.y)))
            })
        {
            return None;
        }
        Some(MoveState {
            x,
            y,
            z,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, ZoneHost};
    use std::sync::Arc;

    fn field(clock: &ManualClock) -> ZoneHost<MobPit> {
        let zone = room_zone(sim::ROOM);
        ZoneHost::new(
            &zone,
            HostConfig::default(),
            Arc::new(clock.clone()),
            RoomConfig::for_zone(&zone, rooms::DEFAULT_SEED).unwrap(),
        )
    }

    #[test]
    fn a_tail_between_two_recovery_bays_cannot_block_both() {
        let mut fleet = Fleet::default();
        // Occupy the primary bay and the two midpoints that used to
        // simultaneously disqualify all four alternates.
        fleet.0[0] = Stand { slot: 1, ..HOME[1] };
        for (i, x) in [(2, 61.), (3, 113.)] {
            fleet.0[i] = Stand {
                x,
                y: -18.,
                ..HOME[i]
            };
        }
        fleet.recover(2);
        let bay = fleet.0[1];
        assert_eq!(bay.z, islands::terrain(rooms::DEFAULT_SEED, bay.x, bay.y));
        assert!(fleet
            .0
            .iter()
            .all(|v| v.slot == 2 || (v.x - bay.x).hypot(v.y - bay.y) > 13.));
    }

    #[test]
    fn recovery_keeps_occupied_bays_clear_and_resumes_at_an_available_door() {
        let mut fleet = Fleet::default();
        fleet.0[0] = Stand {
            slot: 1,
            occupied: true,
            ..HOME[1]
        };
        fleet.recover(2);
        assert_eq!(fleet.0[0].x, HOME[1].x);
        assert!((fleet.0[0].x - fleet.0[1].x).abs() > 13.);
        let seed = rooms::DEFAULT_SEED;
        for v in &fleet.0 {
            let [x, y] = v.step();
            assert!(!islands::solid(seed, x, y, v.z, 0.45));
        }
        fleet.0[0] = HOME[0];
        for i in [1, 3] {
            fleet.0[i] = Stand {
                x: 2110. + i as f32 * 18.,
                z: 24.,
                y: 0.,
                ..HOME[i]
            };
        }
        let [x, y] = fleet.0[3].step();
        let place = Parked {
            principal: "South".into(),
            underground: false,
            x,
            y,
            hp: PLAYER_HP,
            face: 0.,
        };
        assert_eq!(fleet.resume(seed, &place).unwrap().z, 24.);
        fleet.prepare_apron();
        assert_eq!(fleet.0[3], HOME[3]);
        assert_eq!(fleet.0[1].x, 2128.);
        assert!(fleet.resume(seed, &place).is_some());
        fleet.0[1].occupied = true;
        assert!(fleet.resume(seed, &place).is_none());
        fleet.recover(2);
        assert!(fleet.resume(seed, &place).is_none());
    }

    #[test]
    fn returning_from_the_market_walks_back_to_the_plane_after_room_sleep() {
        use islands::west::{COPPERCROSS, DECK, TERMINAL};
        let seed = rooms::DEFAULT_SEED;
        let door = Parked {
            principal: "Return".into(),
            underground: false,
            x: TERMINAL.center[0],
            y: TERMINAL.center[1] - TERMINAL.half[1] - 2.,
            hp: PLAYER_HP,
            face: 0.,
        };
        let mut fleet = Fleet::default();
        assert!(fleet.resume(seed, &door).is_none());
        let [west, south, east, north] = COPPERCROSS;
        // Normal rollout from the east, plus both ends of the 720 m strip.
        for x in [-16162., east - 4., west + 4.] {
            let mut parked = Fleet::default();
            parked.0[1] = Stand {
                x,
                y: (south + north) * 0.5,
                z: DECK,
                heading: std::f32::consts::PI,
                ..HOME[1]
            };
            fleet.restore(seed, parked.save(&BTreeMap::new()));
            let at = fleet
                .resume(seed, &door)
                .expect("the runway is walkable from arrivals");
            assert_eq!([at.x, at.y, at.z], [door.x, door.y, DECK]);
            assert_eq!(fleet.0[1], parked.0[1]);
            fleet.0[1].occupied = true;
            assert!(fleet.resume(seed, &door).is_none());
        }
    }

    #[test]
    fn competing_pilots_cannot_duplicate_an_aircraft_and_the_parked_position_survives_sleep() {
        let clock = ManualClock::new();
        let mut host = field(&clock);
        let zone = room_zone(sim::ROOM);
        let clients = ["North", "West"].map(|name| {
            let claims = TicketClaims::new(name, &zone, u64::MAX, name, Role::Player);
            host.join(&claims, 0, "").unwrap().client
        });
        let ids = host.zone().players.keys().copied().collect::<Vec<_>>();
        let [x, y] = HOME[1].step();
        for id in &ids {
            let p = host.zone_mut().players.get_mut(id).unwrap();
            p.state = MoveState {
                x,
                y,
                ..Default::default()
            };
        }
        let mut seq = 0;
        let mut run = |host: &mut ZoneHost<MobPit>, n, buttons, mx, my| {
            for _ in 0..n {
                seq += 1;
                for client in clients {
                    let input = PitInput {
                        buttons,
                        mx,
                        my,
                        ..Default::default()
                    };
                    host.push_input(client, seq, seq, &input.to_payload());
                }
                clock.advance(Duration::from_micros(33334));
                host.advance();
                host.drain_outbound();
            }
        };
        run(&mut host, 24, PitInput::INTERACT, 0, 0);
        assert_eq!(host.zone().players[&ids[0]].pilot.phase, Phase::Boarding);
        assert_eq!(host.zone().players[&ids[1]].pilot.phase, Phase::Walk);
        let pilot = &host.zone().players[&ids[0]];
        let view = pilot.view().unwrap();
        assert_eq!(view.motor & 15, 2);
        let [motor, tilt, course, door] = pilot.pilot.words();
        assert_eq!(view.motor, motor);
        assert_eq!(
            view.instruments,
            [tilt.to_le_bytes(), course.to_le_bytes(), door.to_le_bytes()].concat()
        );
        assert!(host.zone().players[&ids[1]]
            .view()
            .unwrap()
            .instruments
            .is_empty());
        assert!(host.zone().fleet.as_ref().unwrap().0[1].occupied);
        run(&mut host, i32::from(sim::BOARD), PitInput::INTERACT, 0, 0);
        let pilot = &host.zone().players[&ids[0]];
        assert_eq!(pilot.pilot.phase, Phase::Cold);
        let view = pilot.view().unwrap();
        assert_eq!(view.motor & 15, 2);
        // The approach clears when seated. This stand faces due east.
        assert!(view.instruments.is_empty());
        run(&mut host, 1, PitInput::ATTACK, 0, 0);
        run(&mut host, 113, 0, 0, 127);
        run(&mut host, 140, 0, 0, -127);
        let stop = host.zone().players[&ids[0]].state;
        assert!(
            stop.x > 30. && stop.grounded() && sim::speed(stop) < 0.1,
            "{stop:?}"
        );
        run(
            &mut host,
            i32::from(sim::BOARD) + 64,
            PitInput::INTERACT,
            0,
            0,
        );
        let parked = host.zone().fleet.as_ref().unwrap().0[1];
        assert!(!parked.occupied);
        assert_eq!(parked.x, stop.x);
        let exiting = &host.zone().players[&ids[0]];
        let (sin, cos) = sim::direction(exiting.face);
        assert!((parked.x - exiting.state.x) * cos + (parked.y - exiting.state.y) * sin > 1.);
        let bytes = host.hibernate_state().unwrap();
        let mut restored = field(&clock);
        restored.restore(&bytes, "");
        assert_eq!(restored.zone().fleet.as_ref().unwrap().0[1], parked);
    }
}
