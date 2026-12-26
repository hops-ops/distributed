//! Choose seats from the live occupants, never from a client-supplied id.
//! A passenger follows the driver after all inputs and collision responses,
//! independently of whose commands happened to run first this tick.
use super::*;
use rooms::street::{Boarding, Seat, STOP};

/// One sparse row per actor: entity (u32), plate and seat (u16), little endian.
/// No new predicted state or updates per animation frame.
pub(super) fn cabins(players: &BTreeMap<PlayerId, Player>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for p in players.values() {
        if let Some((handle, _)) = p.pull {
            bytes.extend(p.id.0.to_le_bytes());
            bytes.extend(handle.to_le_bytes());
        }
    }
    bytes
}

#[derive(Default)]
pub(super) struct Cabins {
    riders: Vec<(PlayerId, MoveState)>,
    pulls: Vec<(PlayerId, PlayerId)>,
}

fn stopped(s: MoveState) -> bool {
    s.grounded() && s.vx.hypot(s.vy) <= STOP
}

fn aboard(s: MoveState, v: Vehicle) -> bool {
    Vehicle::under(s).is_some_and(|a| a.same_spot(v))
}

impl Player {
    fn pull_from(&mut self, rider: MoveState, tick: u64) {
        let v = Vehicle::under(rider).unwrap();
        let seat = Seat::of(rider.travel);
        let door = v.point(seat.doorway(v.drive.kind().unwrap()), 0.);
        self.face = (door[1] - self.state.y).atan2(door[0] - self.state.x);
        self.swing_anim = 0;
        self.melee = melee::Melee::default();
        self.pull = Some((seat.handle(v.drive), tick + u64::from(rider.dash & 63)));
    }
}

impl Cabins {
    pub fn read(players: &BTreeMap<PlayerId, Player>) -> Self {
        Self {
            riders: players
                .iter()
                .filter_map(|(&id, p)| {
                    (!p.leaving && p.dead_until.is_none() && p.state.drive != 0)
                        .then_some((id, p.state))
                })
                .collect(),
            ..Default::default()
        }
    }

    pub fn update(&mut self, id: PlayerId, state: MoveState) {
        if let Some((_, old)) = self.riders.iter_mut().find(|(who, _)| *who == id) {
            *old = state;
        } else if state.drive != 0 {
            self.riders.push((id, state));
        }
    }

    pub fn waiting(&self, s: MoveState) -> bool {
        let Some(v) = Vehicle::of(s) else {
            return false;
        };
        s.dash == 0
            && stopped(s)
            && self
                .riders
                .iter()
                .any(|(_, p)| p.dash != 0 && Seat::of(p.travel).passenger() && aboard(*p, v))
    }

    fn nearest(&self, feet: MoveState, pull: bool) -> Option<Vehicle> {
        self.riders
            .iter()
            .filter(|(_, p)| stopped(*p) && (pull || !Seat::of(p.travel).passenger()))
            .filter_map(|(_, p)| Vehicle::under(*p))
            .filter(|v| v.drive.kind().is_some_and(|k| k.enclosed()) && v.reachable(feet))
            .min_by(|a, b| {
                a.nearest(feet.x, feet.y)
                    .total_cmp(&b.nearest(feet.x, feet.y))
            })
    }

    fn occupied(&self, v: Vehicle) -> u8 {
        self.riders
            .iter()
            .filter(|(_, p)| aboard(*p, v))
            .fold(0, |mask, (_, p)| mask | Seat::of(p.travel).mask())
    }

    pub fn board(&self, feet: MoveState) -> Option<MoveState> {
        let v = self.nearest(feet, false)?;
        let seat = v.door(feet, !self.occupied(v))?;
        Some(v.board(feet, seat))
    }

    pub fn request_pull(&mut self, id: PlayerId, feet: MoveState) {
        let Some(v) = self.nearest(feet, true) else {
            return;
        };
        let Some(seat) = v.door(feet, self.occupied(v)) else {
            return;
        };
        if let Some(&(target, _)) = self
            .riders
            .iter()
            .find(|(_, p)| aboard(*p, v) && p.dash == 0 && Seat::of(p.travel) == seat)
        {
            self.pulls.push((id, target));
        }
    }

    pub fn finish(mut self, pit: &mut MobPit, ctx: &mut Ctx<'_, MobPit>) {
        // A handoff may deliver adjacent passengers before their driver.
        // Keep waiting briefly for an independently admitted, moving car.
        // A duplicate plate elsewhere in the district is never a match.
        for (who, state) in &mut self.riders {
            if let Some(p) = pit.players.get(who) {
                *state = p.state;
            }
        }
        for (&id, p) in &mut pit.players {
            if p.leaving || p.dead_until.is_some() || !Seat::of(p.state.travel).passenger() {
                p.waiting_for_driver = None;
                continue;
            }
            let Some(last) = Vehicle::under(p.state) else {
                continue;
            };
            let mut vehicle = None;
            let mut distance = 4.5;
            let mut consider = |v: Vehicle, speed: [f32; 3], air: u8| {
                if v.drive.id() != last.drive.id() || (v.z - last.z).abs() > 2. {
                    return;
                }
                let d = (v.x - last.x).hypot(v.y - last.y);
                if d < distance {
                    vehicle = Some((v, speed, air));
                    distance = d;
                }
            };
            for &(_, s) in &self.riders {
                if let Some(v) = Vehicle::of(s) {
                    consider(v, [s.vx, s.vy, s.vz], s.air);
                }
            }
            for &v in &pit.movement.parking().0 {
                consider(v, [0.; 3], 0);
            }
            if let Some((v, [vx, vy, vz], air)) = vehicle {
                v.carry(&mut p.state);
                (p.state.vx, p.state.vy, p.state.vz, p.state.air) = (vx, vy, vz, air);
                p.face = v.drive.yaw();
                p.waiting_for_driver = None;
            } else {
                let start = p.waiting_for_driver.get_or_insert(ctx.tick());
                if ctx.tick().saturating_sub(*start) > 60 {
                    p.state = pit
                        .movement
                        .leave_vehicle(p.state)
                        .unwrap_or_else(|| spawn_state(id, pit.movement.ground()));
                }
            }
            ctx.set_view(id, View::new(p.state.x, p.state.y, VIEW_RADIUS));
        }

        for (who, target) in self.pulls {
            let Some(actor) = pit
                .players
                .get(&who)
                .filter(|p| !p.leaving && p.dead_until.is_none())
            else {
                continue;
            };
            let feet = actor.state;
            let Some(rider) = pit.players.get_mut(&target).filter(|p| {
                !p.leaving && p.dead_until.is_none() && p.state.dash == 0 && stopped(p.state)
            }) else {
                continue;
            };
            let Some(exit) = pit.movement.pull_out(rider.state, feet) else {
                continue;
            };
            rider.state = Boarding::pull(rider.state, exit);
            let taken = rider.state;
            let actor = pit.players.get_mut(&who).unwrap();
            actor.pull_from(taken, ctx.tick());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, Viewer, ZoneHost};
    use std::sync::Arc;

    #[test]
    fn a_full_car_moves_as_one_body_and_only_clear_seats_can_be_taken() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.20.-60";
        let mut host = ZoneHost::<MobPit>::new(
            zone,
            HostConfig::default(),
            Arc::new(clock.clone()),
            RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
        );
        let car = host.zone().movement.parking().0[0];
        let people = [(0., 1.5), (0., -1.5), (-1., 1.5), (-1., -1.5), (-1., -1.5)];
        let ids: Vec<_> = people
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| {
                let name = format!("seat{i}");
                let claims = TicketClaims::new(&name, zone, u64::MAX, &name, Role::Player);
                let joined = host.join(&claims, 0, "").unwrap();
                let Viewer::Player(id) = joined.viewer else {
                    panic!()
                };
                let [x, y] = car.point(x, y);
                host.zone_mut().place_player(id, x, y);
                (id, joined.client)
            })
            .collect();
        let mut seq = 0;
        let mut step = |room: &mut ZoneHost<MobPit>, buttons: [u16; 5], gas: i8| {
            seq += 1;
            for (i, &(_, client)) in ids.iter().enumerate() {
                let input = PitInput {
                    buttons: buttons[i] | PitInput::EXPLORE,
                    my: if i == 0 {
                        gas
                    } else {
                        -127 * i8::from(i == 2 && gas != 0)
                    },
                    ..Default::default()
                };
                room.push_input(client, seq, seq, &input.to_payload());
            }
            clock.advance(Duration::from_micros(33_334));
            room.advance();
            room.drain_outbound();
        };
        let state = |room: &ZoneHost<MobPit>, i: usize| room.zone().players[&ids[i].0].state;
        let f = PitInput::INTERACT;
        let pull = f | PitInput::SEED_ONE;
        step(&mut host, [f; 5], 0);
        for (i, seat) in Seat::ALL.into_iter().enumerate() {
            let s = state(&host, i);
            assert_eq!(
                (Drive(s.drive).id(), Seat::of(s.travel)),
                (121, seat),
                "rider {i}"
            );
            assert_ne!(s.dash, 0);
        }
        assert_eq!(state(&host, 4).drive, 0, "one rear right seat");
        for _ in 0..55 {
            step(&mut host, [0; 5], 0);
        }
        assert!(!host
            .zone()
            .movement
            .parking()
            .0
            .iter()
            .any(|v| v.drive.id() == 121));
        let dent = 0x6100_f101;
        host.zone_mut()
            .players
            .get_mut(&ids[0].0)
            .unwrap()
            .state
            .dents = dent;
        for _ in 0..26 {
            step(&mut host, [0; 5], 127);
        }
        let s = state(&host, 0);
        assert!(s.vy > 1. && s.y > car.y + 0.4, "{s:?}");
        for i in 1..4 {
            let p = state(&host, i);
            assert_eq!([p.x, p.y, p.z, p.vx, p.vy], [s.x, s.y, s.z, s.vx, s.vy]);
            assert_eq!(p.dents, dent);
        }
        step(&mut host, [0, f, 0, 0, pull], 0);
        assert_eq!(state(&host, 1).dash, 0, "no opening in traffic");
        for _ in 0..30 {
            step(&mut host, [PitInput::ATTACK, 0, 0, 0, 0], 0);
        }
        let here = Vehicle::of(state(&host, 0)).unwrap();
        assert!(stopped(state(&host, 0)));
        let [x, y] = here.point(-0.95, -1.5);
        host.zone_mut().place_player(ids[4].0, x, y);
        step(&mut host, [0, 0, 0, 0, pull], 0);
        let p = state(&host, 3);
        assert!(Boarding::read(p.dash, p.cd, p.buf).unwrap().pulled);
        let actor = &host.zone().players[&ids[4].0];
        let shown = actor.view().unwrap();
        let mut packet = actor.id.0.to_le_bytes().to_vec();
        packet.extend(Seat::REAR_RIGHT.handle(car.drive).to_le_bytes());
        assert_eq!(host.zone().view().unwrap().cabins, packet);
        assert_eq!(shown.swing, 0);
        for _ in 0..55 {
            step(&mut host, [0; 5], 0);
        }
        assert_eq!(state(&host, 3).drive, 0);
        assert!(host.zone().players[&ids[4].0].pull.is_none());
        assert!(Vehicle::of(state(&host, 0)).unwrap().same_spot(here));
        assert!(!host
            .zone()
            .movement
            .parking()
            .0
            .iter()
            .any(|v| v.drive.id() == 121));
        let [x, y] = here.point(0., 1.5);
        host.zone_mut().place_player(ids[4].0, x, y);
        step(&mut host, [0, 0, 0, 0, pull], 0);
        for _ in 0..55 {
            step(&mut host, [0; 5], 0);
        }
        assert_eq!(state(&host, 0).drive, 0);
        assert!(state(&host, 1).drive != 0 && state(&host, 2).drive != 0);
        assert_eq!(
            host.zone()
                .movement
                .parking()
                .0
                .iter()
                .filter(|v| v.same_spot(here))
                .count(),
            1
        );
        step(&mut host, [0, 0, 0, 0, f], 0);
        assert_eq!(Drive(state(&host, 4).drive).id(), 121);
        assert_eq!(state(&host, 4).dents, dent);
        assert!(!host
            .zone()
            .movement
            .parking()
            .0
            .iter()
            .any(|v| v.drive.id() == 121));
    }
}
