//! Grenades have sparse reports. The client follows the same gravity step
//! between reports. Only the room starts fuses and decides blast exposure.
use super::*;

const PIN: u8 = 0;
const THROW: u8 = 1;
const BOUNCE: u8 = 2;
const STUCK: u8 = 3;
const REST: u8 = 4;
const BURST: u8 = 5;
const GONE: u8 = 6;

#[derive(Default)]
pub(super) struct Pouch {
    next: u16,
    live: Vec<Live>,
    clouds: Vec<Smoke>,
}

struct Live {
    player: PlayerId,
    by: u32,
    id: u16,
    g: Grenade,
    flight: Flight,
    holding: bool,
    resting: bool,
    bounces: u8,
    step: u16,
    bout: Option<u64>,
    pinned: u64,
    lit: Option<u64>,
    on: u32,
    updated: u64,
}

struct Smoke {
    player: PlayerId,
    bout: Option<u64>,
    by: u32,
    id: u16,
    burst: Point,
    born: u64,
}

/// Pouches share a bounded room pool. A third cloud from one player
/// displaces that player's oldest, even when the room also reached its cap.
fn evict_cloud(clouds: &[Smoke], owner: PlayerId) -> Option<usize> {
    let mut mine = clouds
        .iter()
        .enumerate()
        .filter(|(_, c)| c.player == owner)
        .map(|(i, _)| i);
    if let Some(first) = mine.next() {
        if 1 + mine.count() >= CLOUD.per_fighter {
            return Some(first);
        }
    }
    (clouds.len() >= CLOUD.per_room).then_some(0)
}

fn millis(tick: u64, start: u64) -> u64 {
    tick.saturating_sub(start) * 1000 / 30
}

impl Smoke {
    fn report(&self, tick: u64, what: u8) -> PitEvent {
        let [x, y, z] = self.burst;
        PitEvent::Smoke {
            by: self.by,
            cloud: self.id,
            what,
            x,
            y,
            z,
            age: millis(tick, self.born) as u16,
        }
    }
}

impl Ordnance {
    pub fn greet(&self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId) {
        for cloud in &self.thrown.clouds {
            ctx.send(id, &cloud.report(ctx.tick(), 0));
        }
        for item in &self.thrown.live {
            let what = if item.holding {
                PIN
            } else if item.resting {
                REST
            } else {
                THROW
            };
            ctx.send(id, &item.event(what, Vec::new()));
        }
    }

    pub fn obscured(&self, tick: u64, from: Point, to: Point) -> bool {
        self.thrown
            .clouds
            .iter()
            .any(|c| CLOUD.blocks(CLOUD.centre(c.burst), millis(tick, c.born) as f32, from, to))
    }
}

impl Pouch {
    /// Repeat 1..3 while holding the pin, 4..6 on release or 7..9 for a lob.
    /// A short tap can do both in one accepted input.
    pub fn command(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        (player, p): (PlayerId, &mut Player),
        action: u16,
        aim: Ray,
        bout: Option<u64>,
    ) -> bool {
        let Ray {
            origin: eye, dir, ..
        } = aim;
        let tick = ctx.tick();
        let mut held = self
            .live
            .iter()
            .position(|a| a.player == player && a.holding);
        if (1..=9).contains(&action) && held.is_none() {
            if self.live.iter().filter(|a| a.player == player).count() >= grenades::POUCH.live {
                return true;
            }
            let Some(g) = Grenade::of(((action - 1) % 3) as u8) else {
                return true;
            };
            let count = if g.smoke() {
                &mut p.hands.smoke
            } else {
                &mut p.hands.grenades
            };
            if *count == 0 {
                return true;
            }
            *count -= 1;
            self.next = self.next.wrapping_add(1);
            let a = Live {
                player,
                by: p.id.0,
                id: self.next,
                g,
                flight: Flight::launch(eye, dir, 0.),
                holding: true,
                resting: false,
                bounces: 0,
                step: 0,
                bout,
                pinned: tick,
                lit: (!g.lit_on_sticking).then_some(tick),
                on: 0,
                updated: tick,
            };
            p.approach.provoke();
            ctx.broadcast(&a.event(PIN, Vec::new()));
            held = Some(self.live.len());
            self.live.push(a);
        }
        let Some(index) = held else {
            return false;
        };
        let item = &mut self.live[index];
        item.flight.at = eye;
        item.updated = tick;
        if !(1..=3).contains(&action) {
            item.release(
                ctx,
                dir,
                if action == 0 {
                    0.
                } else {
                    item.g.speed(action >= 7)
                },
            );
        }
        true
    }

    pub fn step(&mut self, room: &mut MobPit, ctx: &mut Ctx<'_, MobPit>) {
        let tick = ctx.tick();
        let clouds = &mut self.clouds;
        clouds.retain(|c| {
            if c.bout == room.practice.round(c.player) && millis(tick, c.born) < CLOUD.life_ms() {
                return true;
            }
            ctx.broadcast(&c.report(tick, 1));
            false
        });
        self.live.retain_mut(|a| {
            if a.bout != room.practice.round(a.player) {
                ctx.broadcast(&a.event(GONE, Vec::new()));
                return false;
            }
            if a.holding
                && (tick.saturating_sub(a.updated) > 6
                    || millis(tick, a.pinned) > 8000
                    || room.practice.holding(a.player)
                    || room
                        .players
                        .get(&a.player)
                        .is_none_or(|p| p.dead_until.is_some() || p.leaving))
            {
                a.release(ctx, [0.; 3], 0.);
            }
            if !a.holding {
                if a.on != 0 {
                    if let Some(feet) = a.attached_feet(room) {
                        a.flight.at = along(feet, a.flight.velocity, 1.);
                    } else {
                        a.on = 0;
                        a.flight.velocity = [0.; 3];
                        ctx.broadcast(&a.event(REST, Vec::new()));
                    }
                }
                if !a.resting
                    && (u64::from(a.step) * 1000 >= a.g.flight_ms * 30
                        || a.flight.at[0].abs() > movement::HALF
                        || a.flight.at[1].abs() > movement::HALF)
                {
                    ctx.broadcast(&a.event(GONE, Vec::new()));
                    return false;
                }
                a.step += 1;
                if !a.resting {
                    a.advance(room, ctx);
                }
            }
            if !a
                .lit
                .is_some_and(|start| millis(tick, start) >= a.g.fuse_ms)
            {
                return true;
            }
            let hits = if a.g.smoke() {
                if let Some(index) = evict_cloud(clouds, a.player) {
                    let oldest = clouds.remove(index);
                    ctx.broadcast(&oldest.report(tick, 1));
                }
                let cloud = Smoke {
                    player: a.player,
                    bout: a.bout,
                    by: a.by,
                    id: a.id,
                    burst: a.flight.at,
                    born: tick,
                };
                ctx.broadcast(&cloud.report(tick, 0));
                clouds.push(cloud);
                Vec::new()
            } else {
                a.blast(room, ctx)
            };
            ctx.broadcast(&a.event(BURST, hits));
            false
        });
    }
}

impl Live {
    fn event(&self, what: u8, hits: Vec<ArmsHit>) -> PitEvent {
        let [x, y, z] = self.flight.at;
        let [vx, vy, vz] = self.flight.velocity;
        PitEvent::Thrown {
            by: self.by,
            grenade: self.id,
            kind: self.g.kind,
            what,
            step: self.step,
            x,
            y,
            z,
            vx,
            vy,
            vz,
            on: self.on,
            hits,
        }
    }

    fn release(&mut self, ctx: &mut Ctx<'_, MobPit>, dir: Point, speed: f32) {
        self.holding = false;
        self.flight = Flight::launch(self.flight.at, dir, speed);
        ctx.broadcast(&self.event(THROW, Vec::new()));
    }

    fn attached_feet(&self, room: &MobPit) -> Option<Point> {
        if self.bout.is_some() {
            return room.players.iter().find_map(|(&id, p)| {
                (p.id.0 == self.on && !p.leaving && !room.practice.holding(id))
                    .then_some([p.state.x, p.state.y, p.state.z])
            });
        }
        room.mobs
            .get(self.on as usize - 1)
            .filter(|m| m.state != MobState::Dead)
            .map(|m| [m.x, m.y, m.support.z])
    }

    fn advance(&mut self, room: &MobPit, ctx: &mut Ctx<'_, MobPit>) {
        let [a, b] = self.flight.step();
        let diff = delta(b, a);
        let ray = Ray::new(a, diff, length(diff)).mask(LASER_MASK);
        let time = ctx.rewind().latest().map_or(Duration::ZERO, |f| f.time());
        let hit = ctx.raycast_where(time, &ray, |id| {
            room.mobs
                .get(id.saturating_sub(1) as usize)
                .is_some_and(|m| m.state != MobState::Dead)
        });
        if self.g.sticks && self.bout.is_some() {
            if let Some(duel) = &room.practice.duel {
                // A thrown object meets bodies at the current tick, without
                // hitscan rewind. A wall clips the search before any capsule.
                let targets = room
                    .players
                    .iter()
                    .filter(|(id, _)| **id != self.player && duel.blasted(self.player, **id))
                    .map(|(&id, p)| practice::Body::of(id, p));
                let limit = hit.as_ref().map_or(ray.max_dist, |h| h.distance);
                if let Some((body, at)) = stick_to(&ray, limit, targets) {
                    self.resting = true;
                    self.lit = Some(ctx.tick());
                    self.on = body.entity;
                    self.flight.at = at;
                    self.flight.velocity = delta(at, body.feet);
                    ctx.broadcast(&self.event(STUCK, Vec::new()));
                    return;
                }
            }
        }
        let Some(hit) = hit else {
            return;
        };
        self.flight.at = along(hit.point, hit.normal, grenades::GAP);
        self.bounces += 1;
        let bounce = self.g.bounce(self.flight.velocity, hit.normal);
        let what = if let Some(v) =
            bounce.filter(|_| !self.g.sticks && self.bounces < grenades::BOUNCES)
        {
            self.flight.velocity = v;
            BOUNCE
        } else {
            self.resting = true;
            self.lit.get_or_insert(ctx.tick());
            self.flight.velocity = [0.; 3];
            if self.g.sticks {
                if let Target::Entity(id) = hit.target {
                    let m = &room.mobs[id as usize - 1];
                    self.on = id;
                    self.flight.velocity = delta(self.flight.at, [m.x, m.y, m.support.z]);
                }
                STUCK
            } else {
                REST
            }
        };
        // This leg starts at the end of the step just flown.
        ctx.broadcast(&self.event(what, Vec::new()));
    }

    fn blast(&self, room: &mut MobPit, ctx: &mut Ctx<'_, MobPit>) -> Vec<ArmsHit> {
        let at = along(self.flight.at, [0., 0., 1.], grenades::LIFT);
        let mut hits = Vec::new();
        if let Some(g) = room.practice.duel.as_deref_mut() {
            for (&id, p) in &room.players {
                if !g.blasted(self.player, id) {
                    continue;
                }
                let b = practice::Body::of(id, p);
                let Some((d, part)) =
                    grenades::exposure(at, b.feet, &b.pose.shape(), self.g.radius, |from, to| {
                        !blocked(ctx.colliders(), from, to)
                    })
                else {
                    continue;
                };
                let push = Ray::new(at, delta(b.feet, at), 1.).dir;
                let mut hit = ArmsHit::impact(0, 5, Stuff::Flesh, b.feet, push);
                hit.target = b.entity;
                hit.zone = part as u8;
                (hit.damage, hit.down) = g.blast(
                    self.player,
                    id,
                    self.g.harm(d),
                    ctx.unix_ms(),
                    [push[0] * 4., push[1] * 4.],
                );
                hits.push(hit);
            }
        }
        for i in 0..room.mobs.len() {
            let m = &room.mobs[i];
            if m.state == MobState::Dead {
                continue;
            }
            let h = mob_height(m.tier);
            let radius = tier_stats(m.tier).3;
            let feet = [m.x, m.y, m.support.z];
            let mut nearest = None;
            for z in [
                (at[2] - feet[2]).clamp(radius, h.max(2. * radius) - radius),
                h * 0.5,
                h - radius,
                radius,
            ] {
                let axis = along(feet, [0., 0., 1.], z);
                let v = delta(axis, at);
                let d = length(v);
                let reach = (d - radius).max(0.);
                if reach >= self.g.radius || nearest.is_some_and(|(old, _)| old <= reach) {
                    continue;
                }
                let point = along(at, v, reach / d.max(0.001));
                if !blocked(ctx.colliders(), at, point) {
                    nearest = Some((reach, point));
                }
            }
            let Some((d, point)) = nearest else {
                continue;
            };
            let mut hit = ArmsHit::impact(
                0,
                6,
                Stuff::Flesh,
                point,
                Ray::new(point, delta(at, point), 1.).dir,
            );
            hit.target = m.id.0;
            hit.damage = self.g.harm(d).min(m.hp.clamp(1, 255) as u8);
            room.hurt_mob(ctx, Killer::Here(self.player), i, i32::from(hit.damage));
            hit.down = room.mobs[i].state == MobState::Dead;
            hits.push(hit);
        }
        // Use the actual charge position. Only the damage rays above
        // need a lift off the surface. Smoke never enters this path.
        room.excavate_ground(ctx, self.flight.at, 0., Killer::Here(self.player));
        hits
    }
}

/// Find the first exposed fighter on one chord of the arc.
pub(super) fn stick_to(
    ray: &Ray,
    mut limit: f32,
    bodies: impl Iterator<Item = practice::Body>,
) -> Option<(practice::Body, Point)> {
    let mut first = None;
    for body in bodies {
        if let Some(strike) = body
            .pose
            .shape()
            .meet(body.feet, ray.origin, ray.dir, limit)
        {
            limit = strike.t;
            first = Some((body, ray.at(limit)));
        }
    }
    first
}

#[cfg(test)]
mod excavation_tests {
    use super::*;
    use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, ZoneHost};
    use std::sync::Arc;

    #[test]
    fn grounded_explosives_cut_the_floor_but_airbursts_and_smoke_leave_it_alone() {
        for (kind, height, cuts) in [
            (grenades::FRAG, grenades::GAP, true),
            (grenades::STICKY, grenades::GAP, true),
            (grenades::SMOKE, grenades::GAP, false),
            (grenades::FRAG, 4., false),
        ] {
            let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
            let zone = "pit.0.0";
            let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
            let mut host = ZoneHost::<MobPit>::new(
                zone,
                HostConfig::default(),
                Arc::new(clock.clone()),
                config,
            );
            let claims = TicketClaims::new("miner", zone, u64::MAX, "grenade", Role::Player);
            host.join(&claims, 0, "").unwrap();
            let player = *host.zone().players.keys().next().unwrap();
            let g = Grenade::of(kind).unwrap();
            let at = [
                7.,
                0.,
                host.zone().movement.terrain().surface(7., 0.).unwrap().0 + height,
            ];
            host.zone_mut().ordnance.thrown.live.push(Live {
                bout: None,
                player,
                by: 1,
                id: 1,
                g,
                flight: Flight::launch(at, [0., 0., 1.], 0.),
                holding: false,
                resting: true,
                bounces: 0,
                step: 0,
                pinned: 0,
                lit: Some(0),
                on: 0,
                updated: 0,
            });
            for _ in 0..(g.fuse_ms * 30 / 1000 + 2) {
                clock.advance(Duration::from_micros(33_334));
                host.advance();
                host.drain_outbound();
            }
            assert!(host.zone().ordnance.thrown.live.is_empty());
            assert_eq!(
                !host.zone().earth.is_empty(),
                cuts,
                "kind {kind}, height {height}"
            );
        }
    }

    #[test]
    fn sticky_holds_the_nearest_body_but_cover_wins() {
        let ray = Ray::new([0., 0., 1.2], [1., 0., 0.], 10.);
        let body = |i| practice::Body {
            player: PlayerId(i),
            entity: 1000 + i,
            feet: [i as f32, 0., 0.],
            pose: rooms::arms::regions::Pose::of(0, 0.),
        };
        for ids in [[6, 3], [3, 6]] {
            let bodies = ids.map(body);
            assert!(stick_to(&ray, 2., bodies.into_iter()).is_none());
            let (target, hit) = stick_to(&ray, 10., bodies.into_iter()).unwrap();
            assert_eq!(target.entity, 1003);
            let moved = along([4., 0., 0.], delta(hit, target.feet), 1.);
            assert!((moved[0] - hit[0] - 1.).abs() < 1e-5);
        }
    }

    #[test]
    fn smoke_limits_displace_the_correct_oldest_cloud() {
        let cloud = |i| Smoke {
            player: PlayerId(i),
            bout: None,
            by: i + 1,
            id: 1,
            born: 0,
            burst: [0.; 3],
        };
        let mut all = vec![cloud(0), cloud(1), cloud(1)];
        assert_eq!(evict_cloud(&all, PlayerId(0)), None);
        assert_eq!(evict_cloud(&all, PlayerId(1)), Some(1));
        all.extend((3..CLOUD.per_room as u32).map(cloud));
        assert_eq!(evict_cloud(&all, PlayerId(4)), Some(0));
        assert_eq!(evict_cloud(&all, PlayerId(1)), Some(1));
    }
}
