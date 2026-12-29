//! One authority owns the traffic interactions in a block. Record every
//! consumed command so a fast car cannot skip over a pedestrian when the
//! client delivers several inputs together. Screen effects only replay
//! confirmed contacts and never deal damage.

use super::*;
use rooms::street::{
    crowd::{population, Person, Traffic},
    incident::{self, Incident},
    taxi::Walker,
    Impact, Kind, Obstacle,
};

pub(super) struct Street {
    people: Vec<Person>,
    pub(super) ruts_dirty: bool,
    pub(super) alighting: Vec<seating::Rider>,
    incidents: Vec<Incident>,
    /// A continuous shove is a single hit until the bodies separate.
    touching: Vec<(EntityId, u64)>,
}

impl Street {
    pub fn new(ctx: &PitRoomContext, city: bool) -> Self {
        Self {
            people: if city { population(ctx) } else { Vec::new() },
            ruts_dirty: false,
            incidents: Vec::new(),
            alighting: Vec::new(),
            touching: Vec::new(),
        }
    }
    pub fn packet(&self) -> Vec<u8> {
        incident::pack(&self.people, &self.incidents)
    }
    fn touch(&mut self, id: EntityId, tick: u64) -> bool {
        if let Some((_, last)) = self.touching.iter_mut().find(|(who, _)| *who == id) {
            *last = tick;
            return false;
        }
        self.touching.push((id, tick));
        true
    }
    fn record(&mut self, hit: Incident) {
        if self
            .incidents
            .iter()
            .rev()
            .take_while(|e| hit.time - e.time < 0.16)
            .any(|e| e.kind == hit.kind && (hit.at[0] - e.at[0]).hypot(hit.at[1] - e.at[1]) < 1.3)
        {
            return;
        }
        self.incidents.push(hit);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pass {
    id: PlayerId,
    start: MoveState,
    end: MoveState,
    hit: Option<Impact>,
    other: Option<PlayerId>,
}

pub(super) fn bump(v: Vehicle, hull: Vehicle, next: MoveState) -> Impact {
    let [x, y] = v.closest([hull.x, hull.y]);
    let [a, b] = hull.closest([x, y]);
    let d = (x - a).hypot(y - b).max(0.001);
    let direction = [(a - x) / d, (b - y) / d];
    let speed = (next.vx * direction[0] + next.vy * direction[1]).max(0.);
    let r = v.drive.kind().unwrap().chassis().width;
    Impact {
        obstacle: Obstacle::Solid,
        at: [x + r * direction[0], y + r * direction[1], v.z + 0.62],
        direction,
        speed,
    }
}

impl Pass {
    pub fn moving(id: PlayerId, start: MoveState, end: MoveState, hit: Option<Impact>) -> Self {
        Self {
            id,
            start,
            end,
            hit,
            other: None,
        }
    }
    pub fn collision(id: PlayerId, other: PlayerId, start: MoveState, impact: Impact) -> Self {
        Self {
            id,
            start,
            end: start,
            hit: Some(impact),
            other: Some(other),
        }
    }
    fn speed(self) -> f32 {
        self.start.vx.hypot(self.start.vy)
    }
    fn way(self) -> [f32; 2] {
        let d = self.speed().max(0.001);
        [self.start.vx / d, self.start.vy / d]
    }
    fn mass(self) -> f32 {
        match Drive(self.start.drive).kind() {
            Some(Kind::Truck) => 1.32,
            Some(Kind::Car) => 1.,
            Some(Kind::Motorcycle | Kind::Moped) => 0.65,
            _ => 0.34,
        }
    }
    fn hits(self, at: [f32; 3], radius: f32, height: f32) -> bool {
        self.speed() > 1.4 && incident::hits(self.start, self.end, at, radius, height)
    }
    fn damage(self) -> i32 {
        ((self.speed() - 1.).max(0.) * self.mass() * 3.65).round() as i32
    }

    fn knock(self, at: [f32; 3]) -> [f32; 2] {
        let [u, w] = self.way();
        let dx = at[0] - self.start.x;
        let dy = at[1] - self.start.y;
        let side = if u * dy - w * dx >= 0. { 1. } else { -1. };
        let f = (self.speed() * self.mass() * 0.18).clamp(0.36, 2.2);
        let n = side * (self.mass() + f * 0.39);
        [f * u - n * w, f * w + n * u]
    }
}

fn clearance(solids: &Colliders, at: [f32; 3], shift: [f32; 2], radius: f32) -> [f32; 2] {
    let [x, y, z] = at;
    let mut step = [0., 0.];
    for i in 1..=16 {
        let f = i as f32 / 16.;
        let point = [x + f * shift[0], y + f * shift[1]];
        if solids.stops(
            [x, y],
            point,
            radius,
            [z + 0.15, z + 1.32],
            rooms::LAYER_PIECE | rooms::LAYER_FIXTURE | rooms::LAYER_PARKED | rooms::LAYER_SOLID,
        ) {
            break;
        }
        step = [f * shift[0], f * shift[1]];
    }
    step
}

impl MobPit {
    /// A beam arriving from an adjacent room uses the same terminal
    /// hit as a local beam or melee swing, including cars and fixtures.
    pub(super) fn hit_street(&mut self, ctx: &Ctx<'_, Self>, at: [f32; 3], force: u8) -> bool {
        let (kind, way) = if let Some(direction) = self.movement.strike_parked(at, force) {
            (incident::METAL, direction)
        } else {
            if !self.hit_city(at, force) {
                return false;
            }
            let fixture = rooms::street::FITTINGS.iter().position(|&(_, x, y, r, h)| {
                at[2] <= h + 0.03 && (x - at[0]).hypot(y - at[1]) <= r + 0.04
            });
            match fixture {
                Some(i) => {
                    let angle = self.city_damage.fallen(i).unwrap_or(0.);
                    (incident::FIXTURE + i as u8, [angle.cos(), angle.sin()])
                }
                None => return true,
            }
        };
        self.street.record(Incident {
            kind,
            time: ctx.unix_ms() as f64 * 0.001,
            at,
            way,
            speed: 1.8 + f32::from(force) * 1.75,
        });
        true
    }
    pub(super) fn resolve_traffic(&mut self, ctx: &mut Ctx<'_, Self>, passes: Vec<Pass>) {
        let now = ctx.unix_ms() as f64 * 0.001;
        self.street
            .incidents
            .retain(|e| (0.0..incident::LIFE).contains(&(now - e.time)));
        self.street
            .touching
            .retain(|(_, t)| t.saturating_add(26) > self.tick);
        let cab = self
            .tick
            .is_multiple_of(3)
            .then(|| {
                self.movement
                    .parking()
                    .0
                    .iter()
                    .find(|v| v.taxi.is_some())
                    .copied()
            })
            .flatten();
        let mut walkers = Vec::new();
        if !self.street.people.is_empty() {
            let mut traffic: Vec<_> = self
                .movement
                .parking()
                .0
                .iter()
                .filter(|v| v.z.abs() < 1.4)
                .map(|&v| {
                    let [vx, vy] = v.road_velocity();
                    Traffic::new(v, vx, vy)
                })
                .collect();
            traffic.extend(
                self.players
                    .values()
                    .filter(|p| p.state.z.abs() < 1.4)
                    .filter_map(|p| {
                        Some(Traffic::new(Vehicle::of(p.state)?, p.state.vx, p.state.vy))
                    }),
            );
            for i in 0..self.street.people.len() {
                let fall = self.street.incidents.iter().find(|e| e.resident(i));
                let resting = fall.is_some_and(|e| now - e.time < incident::REST);
                let w = self.street.people[i].step(now, &traffic, resting);
                if cab.is_some() {
                    walkers.push(Walker {
                        at: [w.x, w.y],
                        velocity: [w.vx, w.vy],
                    });
                }
                if fall.is_some() {
                    continue;
                }
                let at = [w.x, w.y, 0.];
                let Some(pass) = passes.iter().find(|p| p.hits(at, 0.32, 1.74)) else {
                    continue;
                };
                let way = clearance(ctx.colliders(), at, pass.knock(at), 0.28);
                self.street.record(Incident {
                    kind: i as u8,
                    time: now,
                    at,
                    way,
                    speed: pass.speed(),
                });
                self.absorb(*pass, 0.075);
            }
        }
        for index in 0..self.street.alighting.len() {
            let rider = &self.street.alighting[index];
            if rider.state.drive != 0 || rider.hit.is_some() {
                continue;
            }
            let at = [rider.state.x, rider.state.y, rider.state.z];
            if let Some(&pass) = passes.iter().find(|p| p.hits(at, 0.32, 1.74)) {
                let hit = Incident {
                    kind: incident::PERSON,
                    time: now,
                    at,
                    way: clearance(ctx.colliders(), at, pass.knock(at), 0.28),
                    speed: pass.speed(),
                };
                self.street.alighting[index].hit = Some(hit);
                self.street.record(hit);
                self.absorb(pass, 0.075);
            }
        }
        let mut pressed = false;
        for pass in passes {
            pressed |= self.movement.press_wheels(pass.start, pass.end);
            if let Some(hit) = pass.hit.filter(|h| h.speed >= 0.75) {
                self.crash(ctx, pass, hit, now);
            }
            if pass.speed() < 1.4 || pass.other.is_some() {
                continue;
            }
            self.strike_doors(pass, now);
            self.strike_bodies(ctx, pass, now);
        }
        // Coalesce 30 Hz wheel contacts, flushing the final centimetres
        // immediately on braking, leaving or crossing a room boundary.
        self.street.ruts_dirty |= pressed;
        if self.street.ruts_dirty && (!pressed || self.tick.is_multiple_of(6)) {
            self.earth = self.movement.cuts().pack();
            self.street.ruts_dirty = false;
        }
        if let Some(car) = cab {
            self.taxi_step(ctx, car, walkers);
        }
    }

    fn taxi_step(&mut self, ctx: &mut Ctx<'_, Self>, car: Vehicle, mut walkers: Vec<Walker>) {
        // Players can park in a previously clear lane. Brake for them
        // before the physical sweep has to stop the vehicle.
        let mut motors: Vec<_> = self
            .movement
            .parking()
            .0
            .iter()
            .copied()
            .filter(|v| v.taxi.is_none())
            .collect();
        let mut boarding = false;
        for s in self
            .players
            .values()
            .filter(|p| !p.leaving && p.dead_until.is_none())
            .map(|p| p.state)
            .chain(self.street.alighting.iter().map(|p| p.state))
        {
            if let Some(v) = Vehicle::under(s) {
                if v.same_spot(car) {
                    boarding |= s.dash != 0;
                } else {
                    motors.push(v);
                    if s.vx.hypot(s.vy) > 1.8 {
                        // Yield before committing to a turn across a
                        // through lane, while the other driver has room.
                        for seconds in [0.3, 0.6, 0.9] {
                            motors.push(Vehicle {
                                x: v.x + s.vx * seconds,
                                y: v.y + s.vy * seconds,
                                ..v
                            });
                        }
                    }
                }
            } else if s.z.abs() < 1.5 {
                walkers.push(Walker {
                    at: [s.x, s.y],
                    velocity: [s.vx, s.vy],
                });
            }
        }
        if self.movement.run_taxi(&walkers, &motors, boarding) {
            ctx.set_colliders(self.movement.colliders());
        }
    }

    fn absorb(&mut self, pass: Pass, loss: f32) {
        if let Some(p) = self
            .players
            .get_mut(&pass.id)
            .filter(|p| p.state.drive != 0)
        {
            let retain = (1. - loss / pass.mass()).max(0.22);
            p.state = rooms::canonicalize(MoveState {
                vx: p.state.vx * retain,
                vy: p.state.vy * retain,
                ..p.state
            });
        }
    }

    fn crash(&mut self, ctx: &mut Ctx<'_, Self>, pass: Pass, hit: Impact, now: f64) {
        let Some(v) = Vehicle::of(pass.start) else {
            return;
        };
        let force = hit.speed * pass.mass();
        let kind = match hit.obstacle {
            Obstacle::Fixture(i) if v.breaks(hit) => {
                self.city_changed |= self.city_damage.topple(&self.buildings, i, hit.direction);
                incident::FIXTURE + i as u8
            }
            Obstacle::Parked(_) => {
                if self.movement.shunt(v, hit) {
                    ctx.set_colliders(self.movement.colliders());
                }
                incident::METAL
            }
            Obstacle::Structure => {
                if force > 2.6 {
                    let grade = if force > 8. {
                        3
                    } else if force > 5. {
                        2
                    } else {
                        1
                    };
                    if !self.hit_city(hit.at, grade) {
                        if let Some(ruin) = &mut self.ruin {
                            ruin.ram(
                                Killer::Here(pass.id),
                                hit.at,
                                hit.direction,
                                (force * 0.35).clamp(0.8, 4.6),
                            );
                        }
                    }
                }
                incident::STONE
            }
            _ => incident::METAL,
        };
        if let Some(other) = pass.other {
            for id in [pass.id, other] {
                if let Some(p) = self.players.get_mut(&id) {
                    if let Some(body) = Vehicle::of(p.state) {
                        let dents = body.damage(hit.at, hit.speed, pass.speed());
                        let push = if id == other { 0.34 * force } else { 0. };
                        p.state = rooms::canonicalize(MoveState {
                            vx: p.state.vx + hit.direction[0] * push,
                            vy: p.state.vy + hit.direction[1] * push,
                            dents,
                            ..p.state
                        });
                    }
                }
            }
        }
        self.street.record(Incident {
            kind,
            time: now,
            at: hit.at,
            way: hit.direction,
            speed: hit.speed,
        });
    }

    fn strike_doors(&mut self, pass: Pass, now: f64) {
        if pass.end.z > 2.4 || pass.speed() * pass.mass() < 3.8 {
            return;
        }
        let Some(v) = Vehicle::of(pass.end) else {
            return;
        };
        let Some(from) = Vehicle::of(pass.start) else {
            return;
        };
        for b in &self.buildings {
            for rear in [false, true] {
                if !self.city_damage.stands(b.door_id(rear))
                    || !self.city_damage.stands(b.lintel(rear))
                {
                    continue;
                }
                let [x, y] = b.entrance(rear);
                if v.nearest(x, y) < 0.19 && from.nearest(x, y) >= 0.19 {
                    let at = [x, y, 0.8];
                    self.city_changed |= self.city_damage.strike(&self.buildings, at, 3);
                    self.street.record(Incident {
                        kind: incident::DOOR,
                        time: now,
                        at,
                        way: pass.way(),
                        speed: pass.speed(),
                    });
                }
            }
        }
    }

    fn strike_bodies(&mut self, ctx: &mut Ctx<'_, Self>, pass: Pass, now: f64) {
        let mut hits = Vec::new();
        let speed = pass.speed();
        for (&id, p) in &mut self.players {
            if id == pass.id || p.leaving || p.dead_until.is_some() || p.state.drive != 0 {
                continue;
            }
            let at = [p.state.x, p.state.y, p.state.z];
            if !pass.hits(at, PLAYER_RADIUS, PLAYER_HEIGHT) || !self.street.touch(p.id, self.tick) {
                continue;
            }
            let source = [pass.start.x - at[0], pass.start.y - at[1]];
            let guard = p.defend(source, pass.damage());
            let sector = game_sim::vesper::condition::Body::sector(p.face, source);
            hits.push((id, guard.damage, sector));
            let way = clearance(ctx.colliders(), at, pass.knock(at), PLAYER_RADIUS);
            let scale = if guard.blocked { 1.7 } else { 3.1 };
            // Leave the actual movement to the player's usual swept step.
            // A victim can never be teleported through walls or up a floor.
            p.state = rooms::canonicalize(MoveState {
                vx: way[0] * scale,
                vy: way[1] * scale,
                vz: (speed * 0.31).min(4.5),
                air: rooms::JUMPED,
                dash: 0,
                buf: 0,
                ..p.state
            });
            self.street.record(Incident {
                kind: incident::PERSON,
                time: now,
                at,
                way,
                speed,
            });
        }
        for (id, damage, sector) in hits {
            self.hurt_player(ctx, id, damage, sector);
            self.absorb(pass, 0.10);
        }
        for i in 0..self.mobs.len() {
            let m = &mut self.mobs[i];
            if m.state == MobState::Dead || m.away.is_some() {
                continue;
            }
            let at = [m.x, m.y, m.support.z];
            let radius = tier_stats(m.tier).3;
            if !pass.hits(at, radius, mob_height(m.tier)) || !self.street.touch(m.id, self.tick) {
                continue;
            }
            let way = clearance(ctx.colliders(), at, pass.knock(at), radius);
            let lim = movement::HALF - radius;
            m.x = (m.x + way[0]).clamp(-lim, lim);
            m.y = (m.y + way[1]).clamp(-lim, lim);
            m.state = MobState::Recover;
            m.target = Some(pass.id);
            m.timer = RECOVER_TICKS;
            self.street.record(Incident {
                kind: incident::MOB,
                time: now,
                at,
                way,
                speed,
            });
            self.hurt_mob(ctx, Killer::Here(pass.id), i, pass.damage());
            self.absorb(pass, 0.13);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Collider;

    #[test]
    fn sleeping_before_the_next_earth_update_keeps_the_last_impression() {
        use distributed_game::{HostConfig, ManualClock, ZoneHost};
        let make = || {
            ZoneHost::<MobPit>::new(
                "pit.20.-57",
                HostConfig::default(),
                std::sync::Arc::new(ManualClock::new()),
                RoomConfig::for_zone("pit.20.-57", rooms::DEFAULT_SEED).unwrap(),
            )
        };
        let mut host = make();
        let pit = host.zone_mut();
        let start = MoveState {
            x: 3.,
            y: -14.,
            z: floor_at(pit.movement.ground(), 3., -14.),
            drive: rooms::street::Drive::new(121, 0., 0.).0,
            travel: rooms::street::WHEELS,
            ..Default::default()
        };
        pit.street.ruts_dirty = pit
            .movement
            .press_wheels(start, MoveState { x: 3.3, ..start });
        assert!(pit.street.ruts_dirty && pit.earth.is_empty());
        let expected = pit.movement.cuts().clone();
        let bytes = host.hibernate_state().unwrap();
        let mut restored = make();
        restored.restore(&bytes, "");
        assert_eq!(restored.zone().movement.cuts(), &expected);
        assert_eq!(restored.zone().earth, expected.pack());
    }

    #[test]
    fn a_contact_has_one_impulse_and_cannot_knock_someone_through_a_wall() {
        let mut street = Street::new(
            &PitRoomContext {
                seed: 1,
                x: 20,
                y: -60,
            },
            true,
        );
        assert!(street.touch(EntityId(1), 10));
        assert!(!street.touch(EntityId(1), 11));
        assert!(street.touch(EntityId(2), 11));
        let solids = Colliders::default()
            .with(Collider::aabb([0.95, -1.], [1.10, 1.], 2.9).on_layers(rooms::LAYER_PIECE));
        let way = clearance(&solids, [0., 0., 0.], [2.3, 0.], 0.27);
        assert!((0.5..0.69).contains(&way[0]));
        assert_eq!(
            clearance(&solids, [0., 0., 3.12], [2.3, 0.], 0.27),
            [2.3, 0.]
        );
    }
}
