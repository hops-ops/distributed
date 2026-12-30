//! Choose seats from the live occupants, never from a client-supplied id.
//! A passenger follows the driver after all inputs and collision responses,
//! independently of whose commands happened to run first this tick.
use super::*;
use rooms::street::{Boarding, Parking, Seat, STOP};

#[derive(GameRecord)]
pub(super) struct Handoff {
    pub riding: companion::Handoff,
    pub locals: u8,
}

mod curb;
pub(super) use curb::Rider;
pub use curb::RiderView;

/// One sparse row per actor: entity (u32), plate and seat (u16), local seats (u8).
/// No new predicted state or updates per animation frame.
pub(super) fn cabins(players: &BTreeMap<PlayerId, Player>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for p in players.values() {
        if p.pull.is_some() || p.locals != 0 {
            bytes.extend(p.id.0.to_le_bytes());
            bytes.extend(p.pull.map_or(0, |(handle, _)| handle).to_le_bytes());
            bytes.push(p.locals);
        }
    }
    bytes
}

#[derive(Default)]
pub(super) struct Cabins {
    riders: Vec<(PlayerId, MoveState)>,
    locals: Vec<(PlayerId, u8)>,
    pulls: Vec<PlayerId>,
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
            locals: players
                .iter()
                .filter_map(|(&id, p)| (p.locals != 0).then_some((id, p.locals)))
                .collect(),
            ..Default::default()
        }
    }

    pub fn update(&mut self, id: PlayerId, state: MoveState, locals: u8) {
        if let Some((_, mask)) = self.locals.iter_mut().find(|(who, _)| *who == id) {
            *mask = locals;
        } else if locals != 0 {
            self.locals.push((id, locals));
        }
        if let Some((_, old)) = self.riders.iter_mut().find(|(who, _)| *who == id) {
            *old = state;
        } else if state.drive != 0 {
            self.riders.push((id, state));
        }
    }

    pub fn waiting(&self, s: MoveState, alighting: &[Rider]) -> bool {
        let Some(v) = Vehicle::of(s) else {
            return false;
        };
        s.dash == 0
            && stopped(s)
            && (alighting.iter().any(|r| aboard(r.state, v))
                || self
                    .riders
                    .iter()
                    .any(|(_, p)| p.dash != 0 && Seat::of(p.travel).passenger() && aboard(*p, v)))
    }

    fn nearest(&self, feet: MoveState, parking: &Parking) -> Option<Vehicle> {
        self.riders
            .iter()
            .filter(|(_, p)| stopped(*p))
            .filter_map(|(id, p)| {
                let mut v = Vehicle::of(*p)?;
                v.locals = self
                    .locals
                    .iter()
                    .find(|(who, _)| who == id)
                    .map_or(0, |(_, mask)| *mask);
                Some(v)
            })
            .chain(parking.0.iter().copied())
            .filter(|v| v.reachable(feet))
            .min_by(|a, b| {
                a.nearest(feet.x, feet.y)
                    .total_cmp(&b.nearest(feet.x, feet.y))
            })
    }

    fn occupied(&self, v: Vehicle) -> u8 {
        self.riders
            .iter()
            .filter(|(_, p)| aboard(*p, v))
            .fold(v.locals, |mask, (_, p)| mask | Seat::of(p.travel).mask())
    }

    /// None leaves ordinary mounting to the shared predictor. A full
    /// cabin consumes the edge without claiming any other vehicle.
    pub fn board(&self, feet: MoveState, parking: &Parking) -> Option<MoveState> {
        let v = self.nearest(feet, parking)?;
        let occupied = self.occupied(v);
        if !v.drive.kind()?.enclosed() || occupied & Seat::DRIVER.mask() == 0 {
            return None;
        }
        Some(if let Some(seat) = v.door(feet, !occupied) {
            v.board(feet, seat)
        } else {
            MoveState {
                travel: feet.travel | rooms::living::USING,
                ..feet
            }
        })
    }

    pub fn request_pull(&mut self, id: PlayerId) {
        if !self.pulls.contains(&id) {
            self.pulls.push(id);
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
                let [vx, vy] = v.road_velocity();
                consider(v, [vx, vy, 0.], 0);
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
                        .unwrap_or_else(|| spawn_state(id, pit.movement.ground(), pit.room.room));
                }
            }
            ctx.set_view(id, View::new(p.state.x, p.state.y, VIEW_RADIUS));
        }

        // Recheck proximity and reservations after all collision and seat
        // changes. An occupant can only leave once, even on simultaneous input.
        if self.pulls.is_empty() {
            return;
        }
        self = Self {
            pulls: std::mem::take(&mut self.pulls),
            ..Self::read(&pit.players)
        };
        for &who in &self.pulls {
            let Some(actor) = pit
                .players
                .get(&who)
                .filter(|p| !p.leaving && p.dead_until.is_none() && p.pull.is_none())
            else {
                continue;
            };
            let feet = actor.state;
            let Some(v) = self.nearest(feet, pit.movement.parking()) else {
                continue;
            };
            if !v.drive.kind().is_some_and(|k| k.enclosed()) {
                continue;
            }
            let Some(seat) = v.door(feet, self.occupied(v)) else {
                continue;
            };
            let taken = if v.locals & seat.mask() != 0 {
                if pit
                    .street
                    .alighting
                    .iter()
                    .any(|r| r.handle == seat.handle(v.drive))
                {
                    continue;
                }
                let state = v.board(feet, seat);
                let Some(exit) = pit.movement.pull_out(state, feet) else {
                    continue;
                };
                let taken = Boarding::pull(state, exit);
                pit.street
                    .alighting
                    .push(Rider::new(taken, ctx.tick(), pit.room.seed));
                taken
            } else {
                let Some(rider) = pit.players.values_mut().find(|p| {
                    !p.leaving
                        && p.dead_until.is_none()
                        && p.state.dash == 0
                        && stopped(p.state)
                        && aboard(p.state, v)
                        && Seat::of(p.state.travel) == seat
                }) else {
                    continue;
                };
                let Some(exit) = pit.movement.pull_out(rider.state, feet) else {
                    continue;
                };
                rider.state = Boarding::pull(rider.state, exit);
                rider.state
            };
            pit.players
                .get_mut(&who)
                .unwrap()
                .pull_from(taken, ctx.tick());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, Viewer, ZoneHost};
    use std::sync::Arc;

    #[test]
    fn a_vehicle_on_the_arrival_spot_diverts_only_the_blocked_spawn() {
        use distributed_game::collide::Collider;
        let mut ground = Colliders::default();
        let arrival = |id, ground: &Colliders| spawn_state(PlayerId(id), ground, (20, -60));
        let first = arrival(4, &ground);
        let other = arrival(5, &ground);
        ground.push_with_base(
            Collider::cylinder([first.x, first.y], 0.89, 1.48).on_layers(rooms::LAYER_PARKED),
            0.,
        );
        assert_eq!(arrival(4, &ground), other);
        assert_eq!(arrival(5, &ground), other);
    }

    #[test]
    fn ride_a_taxi_to_its_next_stop_and_save_the_route_without_copying_the_car() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.20.-60";
        let market = || {
            ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
            )
        };
        let mut host = market();
        let claims = TicketClaims::new("guest", zone, u64::MAX, "guest", Role::Player);
        let joined = host.join(&claims, 0, "").unwrap();
        let Viewer::Player(id) = joined.viewer else {
            panic!()
        };
        let mut seq = 0;
        let mut run = |host: &mut ZoneHost<MobPit>, buttons, steps| {
            for _ in 0..steps {
                seq += 1;
                let input = PitInput {
                    buttons: buttons | PitInput::EXPLORE,
                    ..Default::default()
                };
                host.push_input(joined.client, seq, seq, &input.to_payload());
                clock.advance(Duration::from_micros(33_334));
                host.advance();
                host.drain_outbound();
            }
        };
        let taxi = |host: &ZoneHost<MobPit>| {
            let mut cars = host
                .zone()
                .movement
                .parking()
                .0
                .iter()
                .filter(|v| v.taxi.is_some());
            let car = *cars.next().unwrap();
            assert!(cars.next().is_none());
            car
        };
        let car = taxi(&host);
        let [x, y] = car.point(0.35, -1.53);
        host.zone_mut().place_player(id, x, y);
        let visible = host.zone().view().unwrap().parking;
        run(&mut host, 0, 144);
        assert_eq!(host.zone().view().unwrap().parking, visible);
        run(&mut host, PitInput::INTERACT, 1);
        run(&mut host, 0, 25);
        let rider = |host: &ZoneHost<MobPit>| host.zone().players[&id].state;
        assert!(Seat::of(rider(&host).travel).passenger());
        assert!(taxi(&host).same_spot(car), "cab left with its door open");
        let mut moving = false;
        for _ in 0..640 {
            run(&mut host, 0, 1);
            let v = taxi(&host);
            let state = rider(&host);
            assert!(aboard(state, v));
            if !moving && state.vx.hypot(state.vy) > 1. {
                moving = true;
                let mut restored = market();
                restored.restore(&host.hibernate_state().unwrap(), "");
                assert_eq!(taxi(&restored).taxi, v.taxi);
                assert_eq!(
                    host.zone().movement.parking().0.len(),
                    restored.zone().movement.parking().0.len()
                );
            }
            if v.y < -18.4 && state.vx.hypot(state.vy) < 0.01 {
                break;
            }
        }
        assert!(moving && rider(&host).y < -18.4, "{:?}", taxi(&host));
        run(&mut host, PitInput::INTERACT, 1);
        run(&mut host, 0, 52);
        assert_eq!(rider(&host).drive, 0);
        assert!(taxi(&host).locals & Seat::DRIVER.mask() != 0);
    }

    #[test]
    fn legacy_parking_gets_one_route_and_a_taken_cab_stays_taken_after_waking() {
        let market = || {
            ZoneHost::<MobPit>::new(
                "pit.20.-60",
                HostConfig::default(),
                Arc::new(ManualClock::new()),
                RoomConfig::for_zone("pit.20.-60", rooms::DEFAULT_SEED).unwrap(),
            )
        };
        let mut host = market();
        let cab = *host
            .zone()
            .movement
            .parking()
            .0
            .iter()
            .find(|v| v.taxi.is_some())
            .unwrap();
        assert!(host.zone_mut().movement.unseat(cab, Seat::DRIVER));
        let parked = host
            .zone()
            .movement
            .parking()
            .0
            .iter()
            .find(|v| v.same_spot(cab))
            .copied()
            .unwrap();
        let mut locals = 0;
        let state = parked.board(MoveState::default(), Seat::DRIVER);
        assert!(host.zone_mut().movement.transfer_vehicle(
            MoveState::default(),
            state,
            &mut locals
        ));
        let bytes = host.hibernate_state().unwrap();
        let mut restored = market();
        restored.restore(&bytes, "");
        assert!(restored
            .zone()
            .movement
            .parking()
            .0
            .iter()
            .all(|v| v.drive.id() != cab.drive.id()));
        let mut legacy: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        legacy.as_object_mut().unwrap().remove("taxi_seeded");
        let mut upgraded = market();
        upgraded.restore(&serde_json::to_vec(&legacy).unwrap(), "");
        assert_eq!(
            upgraded
                .zone()
                .movement
                .parking()
                .0
                .iter()
                .filter(|v| v.taxi.is_some())
                .count(),
            1
        );
    }

    #[test]
    fn taking_a_locals_car_keeps_the_back_seat_occupied_during_the_ride_and_after_parking() {
        let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
        let zone = "pit.20.-60";
        let mut host = ZoneHost::<MobPit>::new(
            zone,
            HostConfig::default(),
            Arc::new(clock.clone()),
            RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap(),
        );
        let claims = TicketClaims::new("guest", zone, u64::MAX, "guest", Role::Player);
        let joined = host.join(&claims, 0, "").unwrap();
        let Viewer::Player(id) = joined.viewer else {
            panic!()
        };
        let mut seq = 0;
        let mut run = |room: &mut ZoneHost<MobPit>, buttons, gas, steps| {
            for _ in 0..steps {
                seq += 1;
                let input = PitInput {
                    buttons: buttons | PitInput::EXPLORE,
                    my: gas,
                    ..Default::default()
                };
                room.push_input(joined.client, seq, seq, &input.to_payload());
                clock.advance(Duration::from_micros(33_334));
                room.advance();
                room.drain_outbound();
            }
        };
        let parked = |room: &ZoneHost<MobPit>| {
            room.zone()
                .movement
                .parking()
                .0
                .iter()
                .find(|v| v.drive.id() == 128)
                .copied()
        };
        let car = parked(&host).unwrap();
        let f = PitInput::INTERACT;
        let pull = f | PitInput::SEED_ONE;
        assert_eq!(car.locals, 9);
        let [x, y] = car.point(0., 1.52);
        host.zone_mut().place_player(id, x, y);
        run(&mut host, pull, 0, 1);
        let resident = &host.zone().street.alighting[0];
        assert_eq!(resident.handle, 128);
        assert_eq!(resident.state.dash & 192, 192);
        run(&mut host, 0, 0, 60);
        assert_eq!(host.zone().street.alighting[0].state.drive, 0);
        assert_eq!(parked(&host).unwrap().locals, 8);
        run(&mut host, f, 0, 1);
        run(&mut host, 0, 0, 50);
        assert!(parked(&host).is_none());
        assert_eq!(host.zone().players[&id].locals, 8);
        assert_eq!(host.zone().view().unwrap().cabins.last(), Some(&8));
        run(&mut host, 0, 127, 17);
        run(&mut host, PitInput::ATTACK, 0, 45);
        run(&mut host, f, 0, 1);
        run(&mut host, 0, 0, 55);
        let stopped = parked(&host).unwrap();
        assert!(stopped.x < car.x - 0.4);
        assert_eq!(stopped.locals, 8);
        assert_eq!(host.zone().players[&id].locals, 0);
        let packet = host.zone().movement.parking_bytes();
        host.zone_mut().movement.restore_parking(&packet);
        assert_eq!(parked(&host).unwrap().locals, 8);
        let [x, y] = stopped.point(-0.91, -1.52);
        host.zone_mut().place_player(id, x, y);
        run(&mut host, pull, 0, 1);
        run(&mut host, 0, 0, 55);
        assert_eq!(parked(&host).unwrap().locals, 0);
        assert_eq!(host.zone().street.alighting.len(), 2);
        assert!(host
            .zone()
            .street
            .alighting
            .iter()
            .all(|r| r.state.drive == 0));
    }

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
        packet.push(0);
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
