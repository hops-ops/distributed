//! Meridian's firing rules applied to Mob Pit's authoritative, rewound
//! capsules, colliders, breakable ruins and kill receipts. Camera motion,
//! procedural geometry and sound are local and never decide a hit.
use super::*;
use distributed_game::collide::{reflect, RayHit, Target};
use rooms::arms::{
    ballistics::{Flight, Pierce, BODY, GRAVITY, STEP},
    grenades::{self, Grenade},
    loadouts::{Ballistics, Zone as Part, LASER, LAUNCHER},
    smoke::CLOUD,
    surface::Stuff,
    Command,
};

mod crossing;
pub use crossing::GunLeg;
pub mod duel;
mod practice;
pub(super) use practice::Practice;
mod hand;
mod loadout;
pub(super) use loadout::Loadout;
mod stride;
mod thrown;
pub(super) use hand::Hands;
pub(super) use stride::Stride;

type Point = [f32; 3];
const GAP: f32 = 0.002;
/// How long anything flies at most. A rocket that is fired straight up needs 79.
const TICKS: u8 = 90;

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn length(v: Point) -> f32 {
    v[0].hypot(v[1]).hypot(v[2])
}
fn along(p: Point, v: Point, t: f32) -> Point {
    [p[0] + t * v[0], p[1] + t * v[1], p[2] + t * v[2]]
}

fn blocked(world: &Colliders, a: Point, b: Point) -> bool {
    let v = delta(b, a);
    world
        .raycast(&Ray::new(a, v, length(v)).mask(LASER_MASK))
        .is_some()
}

#[derive(Default)]
pub(super) struct Ordnance {
    volleys: Vec<Volley>,
    thrown: thrown::Pouch,
}

struct Volley {
    killer: Killer,
    source: String,
    hops: u8,
    by: u32,
    gun: Ballistics,
    parts: u8,
    shot: u16,
    step: u8,
    origin: Point,
    dir: Point,
    time: Duration,
    bout: Option<u64>,
    rounds: Vec<Round>,
}

struct Round {
    number: u8,
    flight: Flight,
    remainder: Option<f32>,
    bounces: u8,
    distance: f32,
    pierce: Pierce,
    passed: [u32; 2],
}

/// Repeat the client's uniform-area pattern, including unsigned wraparound.
/// A shotgun always sends eight independently swept pellets. A shooter
/// cannot replace them with eight perfectly coincident aim directions.
fn scatter(seed: u16, ads: bool) -> impl FnMut(PitInput) -> Point {
    let mut s = u32::from(seed).wrapping_mul(2654435761) ^ 0x9e3779b9;
    let mut next = move || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        f64::from(s) / 4294967296.
    };
    move |i| {
        let radius = if ads { 2.9 } else { 3.8 } * next().sqrt();
        let theta = std::f64::consts::TAU * next();
        let yaw = i.yaw - (radius * theta.cos()).to_radians() as f32;
        let pitch = i.pitch + (radius * theta.sin()).to_radians() as f32;
        PitInput { yaw, pitch, ..i }.aim_dir()
    }
}

impl Ordnance {
    pub fn command(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        (player, p): (PlayerId, &mut Player),
        input: PitInput,
        client_tick: u32,
        practice: &Practice,
    ) {
        let Some(mut cmd) = input.firearm() else {
            p.hands.stow();
            return;
        };
        if !input.yaw.is_finite()
            || !input.pitch.is_finite()
            || !matches!(
                p.state.travel & rooms::living::MODE,
                rooms::living::FOOT | rooms::living::ICE
            )
        {
            p.hands.stow();
            return;
        }
        if !input.fire() && matches!(cmd.word & 15, 11 | 13..=15) {
            // The frame carries two weapons and no handling command.
            return;
        }
        let competing = practice.competing(player);
        let Some(gun) = Ballistics::with(cmd.slot, cmd.parts) else {
            return;
        };
        let eye = [p.state.x, p.state.y, p.state.z + cmd.eye()];
        let mut origin = along(eye, cmd.offset(input.yaw), 1.);
        if cmd.lean != 0
            && blocked(
                ctx.colliders(),
                eye,
                along(eye, cmd.offset(input.yaw), 1.24),
            )
        {
            cmd.lean = 0;
            origin = eye;
        }
        // FIRE needs the whole serial. Idle and utility commands carry
        // the cosmetic seed and pouch selection alongside the action.
        if !input.fire() {
            if competing {
                p.hands.finish(cmd.word);
            } else {
                p.hands.configure(cmd.word);
            }
        }
        p.hands.hold(cmd, input.pitch, gun);
        if practice.holding(player) {
            return;
        }
        let dir = input.aim_dir();
        if self.thrown.command(
            ctx,
            (player, p),
            if input.fire() { 0 } else { cmd.word & 15 },
            Ray::new(origin, dir, 1.),
            practice.round(player),
        ) {
            return;
        }
        if !input.fire() || input.attack() || p.swing_anim != 0 || !p.hands.trigger(cmd, gun) {
            return;
        }
        p.approach.provoke();
        let timeline = ctx.rewind();
        let time = timeline
            .resolve(ShotTiming {
                client_tick,
                interp_delay: Duration::from_millis(cmd.delay_ms.into()),
            })
            .map(|r| r.time)
            .or_else(|| timeline.latest().map(|f| f.time()))
            .unwrap_or_default();
        let mut pattern = scatter(cmd.word, cmd.ads);
        let rounds = (0..gun.pellets)
            .map(|number| {
                let direction = if gun.pellets > 1 { pattern(input) } else { dir };
                Round {
                    number,
                    flight: Flight::launch(origin, direction, gun.speed),
                    remainder: None,
                    bounces: gun.bounces,
                    distance: 0.,
                    pierce: Pierce::new(gun.penetration),
                    passed: [0; 2],
                }
            })
            .collect();
        self.volleys.push(Volley {
            killer: Killer::Here(player),
            source: String::new(),
            hops: 0,
            by: p.id.0,
            gun,
            parts: cmd.parts,
            shot: cmd.word,
            origin,
            dir,
            time,
            bout: practice.round(player),
            step: 0,
            rounds,
        });
    }
}

impl ArmsHit {
    fn impact(round: u8, kind: u8, stuff: Stuff, [x, y, z]: Point, [nx, ny, nz]: Point) -> Self {
        Self {
            round,
            kind,
            material: stuff as u8,
            x,
            y,
            z,
            nx,
            ny,
            nz,
            ..Default::default()
        }
    }
}

fn surface(world: &Colliders, hit: RayHit) -> Stuff {
    match hit.target {
        Target::Entity(_) => Stuff::Flesh,
        Target::Terrain => Stuff::Earth,
        Target::Static(i) => match world.get(i).map_or(0, |c| c.layers) {
            m if m & (rooms::LAYER_PARKED | rooms::LAYER_FIXTURE) != 0 => Stuff::Metal,
            m if m & LAYER_FLOOR != 0 => Stuff::Earth,
            _ => Stuff::Stone,
        },
    }
}

impl MobPit {
    pub(super) fn bash_mob(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        player: PlayerId,
        strike: Strike,
    ) -> bool {
        use rooms::arms::moves::{STRIKE_ARC, STRIKE_POINTS, STRIKE_REACH};
        let Some(me) = self.players.get(&player) else {
            return false;
        };
        let [x, y, z] = strike.at;
        let chest = [x, y, z + practice::Body::of(player, me).pose.height * 0.7];
        let mut reach = STRIKE_REACH + 0.25;
        let mut nearest = None;
        for (index, mob) in self.mobs.iter().enumerate() {
            if mob.state == MobState::Dead || !mob.within_melee_height(z) {
                continue;
            }
            let radius = tier_stats(mob.tier).3;
            let (dx, dy) = (mob.x - x, mob.y - y);
            let d = dx.hypot(dy);
            if d > radius + reach
                || d > radius && (dy.atan2(dx) - strike.face).cos() < STRIKE_ARC.cos()
            {
                continue;
            }
            let top = mob.support.z + mob_height(mob.tier);
            let h = chest[2].clamp(mob.support.z, top);
            let edge = (d - radius).max(0.);
            let range = edge.hypot(h - chest[2]);
            let scale = edge / d.max(0.001);
            let at = [x + dx * scale, y + dy * scale, h];
            if range > reach || range > 0.001 && blocked(ctx.colliders(), chest, at) {
                continue;
            }
            let (s, c) = strike.face.sin_cos();
            let mut hit = ArmsHit::impact(0, 6, Stuff::Flesh, at, [-c, -s, 0.]);
            hit.target = mob.id.0;
            hit.damage = i32::from(STRIKE_POINTS).min(mob.hp.max(0)) as u8;
            reach = range;
            nearest = Some((index, hit));
        }
        let Some((index, mut hit)) = nearest else {
            return false;
        };
        let by = me.id.0;
        self.hurt_mob(ctx, Killer::Here(player), index, i32::from(hit.damage));
        hit.down = self.mobs[index].state == MobState::Dead;
        ctx.broadcast(&PitEvent::Bash { by, x, y, z, hit });
        true
    }

    pub(super) fn step_ordnance(&mut self, ctx: &mut Ctx<'_, Self>) {
        let mut ordnance = std::mem::take(&mut self.ordnance);
        ordnance.volleys.retain_mut(|v| {
            if let Killer::Here(id) = v.killer {
                if v.bout != self.practice.round(id) {
                    return false;
                }
            }
            let mut hits = Vec::new();
            let mut rounds = std::mem::take(&mut v.rounds);
            rounds.retain_mut(|r| self.sweep(ctx, v, r, &mut hits));
            v.rounds = rounds;
            if v.step == 0 || !hits.is_empty() {
                let [x, y, z] = v.origin;
                let [dx, dy, dz] = v.dir;
                ctx.broadcast(&PitEvent::Gunfire {
                    source: v.source.clone(),
                    by: v.by,
                    shot: v.shot,
                    slot: v.gun.slot,
                    parts: v.parts,
                    step: v.step,
                    x,
                    y,
                    z,
                    dx,
                    dy,
                    dz,
                    hits,
                });
            }
            v.time += Duration::from_secs_f32(1. / 30.);
            v.step += 1;
            !v.rounds.is_empty() && v.step < TICKS
        });
        ordnance.thrown.step(self, ctx);
        self.ordnance = ordnance;
    }

    /// One gravity chord, or the complete instantaneous reflected beam.
    fn sweep(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        v: &Volley,
        r: &mut Round,
        hits: &mut Vec<ArmsHit>,
    ) -> bool {
        let beam = v.gun.slot == LASER;
        let rocket = v.gun.slot == LAUNCHER;
        let (mut from, mut dir, mut left) = if let Some(carry) = r.remainder.take() {
            (v.origin, v.dir, carry)
        } else if beam {
            (v.origin, v.dir, v.gun.range)
        } else {
            let [a, b] = r.flight.step();
            let step = delta(b, a);
            (
                a,
                Ray::new(a, step, 1.).dir,
                length(step).min(v.gun.range - r.distance),
            )
        };
        for leg in 0..=v.gun.bounces.max(2) {
            if left <= GAP {
                return !beam && r.distance < v.gun.range;
            }
            let ray = Ray::new(from, dir, left).mask(LASER_MASK);
            let hit = ctx.raycast_where(v.time, &ray, |id| {
                !r.passed.contains(&id)
                    && self
                        .mobs
                        .get(id.saturating_sub(1) as usize)
                        .is_some_and(|m| m.state != MobState::Dead)
            });
            let training = rooms::arms::yard::practice(self.room.room);
            if training {
                if let Killer::Here(id) = v.killer {
                    let tick = ctx.rewind().latest().map_or(ctx.tick() as f64, |f| {
                        f.tick() as f64 - f.time().saturating_sub(v.time).as_secs_f64() * 30.
                    });
                    if let Some(contact) = self.practice.contact(
                        id,
                        &ray,
                        hit.map_or(left, |h| h.distance),
                        r.passed,
                        tick,
                    ) {
                        let dist = contact.strike.t;
                        let end = ray.at(dist);
                        r.distance += dist;
                        left -= dist;
                        let target = contact.id;
                        let event = self.practice.shoot(ctx, v, r, contact, &ray);
                        hits.push(event);
                        if event.kind == 4 || !r.pierce.through(Some(BODY)) {
                            if rocket {
                                self.rocket(ctx, end, &v.killer);
                            }
                            return false;
                        }
                        r.passed[usize::from(r.pierce.passed - 1)] = target;
                        hits.push(ArmsHit::impact(
                            r.number,
                            7,
                            Stuff::Flesh,
                            along(end, dir, GAP),
                            dir,
                        ));
                        if left <= GAP {
                            return !beam && r.distance < v.gun.range;
                        }
                        from = along(end, dir, GAP);
                        left -= GAP;
                        r.distance += GAP;
                        continue;
                    }
                }
            }
            let mut end = hit.map_or_else(|| ray.at(left), |h| h.point);
            let mut stopped = hit.is_some() || r.distance + left >= v.gun.range - 0.001;
            if rocket {
                // Rounds pass the players by. A rocket does not.
                let others = self.players.iter().filter(|(&id, p)| {
                    !matches!(v.killer, Killer::Here(own) if own == id)
                        && p.dead_until.is_none()
                        && !p.leaving
                        && !self.practice.competing(id)
                });
                let bodies = others.map(|(&id, p)| practice::Body::of(id, p));
                let limit = hit.map_or(left, |h| h.distance);
                if let Some((_, at)) = thrown::stick_to(&ray, limit, bodies) {
                    (end, stopped) = (at, true);
                }
            }
            if let Some(exit) = crossing::leaving(from, end).filter(|_| !training) {
                if beam && leg == 0 {
                    self.landscape.laser(from, exit.point, &self.movement);
                }
                self.forward_round(ctx, v, r, &exit, left, r.bounces);
                hits.push(ArmsHit::impact(
                    r.number,
                    0,
                    Stuff::Stone,
                    exit.point,
                    [0.; 3],
                ));
                return false;
            }
            if rocket && stopped {
                hits.push(ArmsHit::impact(r.number, 0, Stuff::Stone, end, [0.; 3]));
                self.rocket(ctx, end, &v.killer);
                return false;
            }
            if beam && leg == 0 {
                self.landscape.laser(from, end, &self.movement);
            }
            let Some(hit) = hit else {
                r.distance += left;
                if beam
                    || r.distance >= v.gun.range - 0.001
                    || end[0].abs() > movement::HALF
                    || (end[1].abs() > movement::HALF && self.room.room != rooms::arms::yard::RANGE)
                    || end[1] > 94.
                {
                    hits.push(ArmsHit::impact(r.number, 0, Stuff::Stone, end, [0.; 3]));
                    return false;
                }
                return true;
            };
            r.distance += hit.distance;
            left -= hit.distance;
            let block = match hit.target {
                Target::Static(i) if training => {
                    rooms::arms::yard::obstacles(self.room.room).nth(i)
                }
                _ => None,
            };
            let stuff = block.map_or_else(
                || surface(ctx.colliders(), hit),
                |b| rooms::arms::yard::surface(b.kind).stuff,
            );
            let mut event = ArmsHit::impact(r.number, 1, stuff, hit.point, hit.normal);
            if let Target::Entity(id) = hit.target {
                let i = id as usize - 1;
                let mob = &self.mobs[i];
                let part = Part::at((hit.point[2] - mob.support.z) / mob_height(mob.tier));
                event.kind = 6;
                event.target = id;
                event.zone = match part {
                    Part::Body => 0,
                    Part::Head => 1,
                    Part::Limb => 2,
                };
                let points = f32::from(v.gun.points(r.distance, part)) * r.pierce.share();
                event.damage = (points.round() as i32).clamp(1, mob.hp.max(1)) as u8;
                self.hurt_mob(ctx, v.killer.clone(), i, i32::from(event.damage));
                event.down = self.mobs[i].state == MobState::Dead;
                hits.push(event);
                if !r.pierce.through(Some(BODY)) {
                    return false;
                }
                r.passed[usize::from(r.pierce.passed - 1)] = id;
                hits.push(ArmsHit::impact(
                    r.number,
                    7,
                    stuff,
                    along(end, dir, GAP),
                    dir,
                ));
            } else {
                if let Some(b) = block.filter(|b| b.thickness != 0) {
                    let cost = rooms::arms::ballistics::cost(rooms::arms::yard::surface(b.kind));
                    if r.pierce.through(cost) {
                        // Crossing two boards consumes energy once. Trace
                        // again from the far face, including on a short chord.
                        let through = b.exit_distance(end, dir);
                        hits.push(event);
                        if r.distance + through >= v.gun.range {
                            return false;
                        }
                        from = along(end, dir, through + GAP);
                        r.distance += through + GAP;
                        left -= through + GAP;
                        hits.push(ArmsHit::impact(r.number, 7, stuff, from, dir));
                        if left <= GAP {
                            r.flight.at = from;
                            return !beam;
                        }
                        continue;
                    }
                }
                let absorbs = match hit.target {
                    _ if block.is_some_and(|b| b.kind == rooms::arms::yard::MIRROR) => false,
                    Target::Static(i) => ctx
                        .colliders()
                        .get(i)
                        .is_some_and(|c| c.layers & rooms::LASER_ENDS != 0),
                    _ => false,
                };
                if !beam || r.bounces == 0 || absorbs {
                    self.hit_street(ctx, end, 0);
                    if let Some(ruin) = self.ruin.as_mut() {
                        let points = f32::from(v.gun.points(r.distance, Part::Body));
                        let force = ruin::ROUND.map(|v| v * points * r.pierce.share());
                        ruin.shot(v.killer.clone(), from, end, force);
                    }
                    hits.push(event);
                    return false;
                }
                r.bounces -= 1;
                event.kind = 3;
                hits.push(event);
                dir = reflect(dir, hit.normal);
            }
            if left <= GAP {
                return !beam && r.distance < v.gun.range;
            }
            from = along(end, dir, GAP);
            left -= GAP;
            r.distance += GAP;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pellet_spread_is_seeded_in_the_shotgun_cone() {
        let mut a = scatter(85, true);
        let mut b = scatter(85, true);
        let points = (0..8).map(|_| a(PitInput::default())).collect::<Vec<_>>();
        for p in &points {
            assert_eq!(*p, b(PitInput::default()));
            assert!((length(*p) - 1.).abs() < 1e-5 && p[0].acos() <= 2.9_f32.to_radians());
        }
        assert!(points.windows(2).all(|pair| pair[0] != pair[1]));
    }
}
