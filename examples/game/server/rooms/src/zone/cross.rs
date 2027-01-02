//! Play across room boundaries, over zone messages
//! ([`distributed_game::zone_message`]): a laser shot carries on into the
//! room next door, and a mob chasing a player who leaves through a side
//! follows it across.
//!
//! **Laser legs.** A beam that leaves the room through a side (an open
//! side, a doorway, over a wall) hands the rest of its path to the room
//! beyond ([`PitMessage::LaserLeg`], sent on behalf of the shooter). That
//! room resolves it against its own geometry and its own mob history, as
//! old as the shooter's view was (the age, not a clock time: rooms do not
//! share clocks), and credits a kill to the shooter's verified principal.
//! Everyone watching it sees the beam ([`PitEvent::Beam`]).
//!
//! **Mob crossings: a lease** ([`distributed_game::lease`], timings
//! [`LEASE`]). The home room keeps the mob's slot *away* (hidden,
//! [`Away`]); the room it crossed into holds it as a *visitor* ([`Visit`])
//! while its lease holds. The visitor beats every 2/3 s
//! ([`PitMessage::MobBeat`]); the home room answers with a renewal
//! ([`PitMessage::MobLease`]) or a recall. A visitor not renewed for 6 s
//! is dropped; an away slot with no beat for 10 s comes back home. The
//! visitor always lapses first, so the mob is never live in two rooms; a
//! lost message or a crashed or sleeping room costs it at most the grace,
//! never the mob. A visitor that loses its target walks back to where it came in
//! and goes home ([`PitMessage::MobHome`]); one that is killed tells its
//! home ([`PitMessage::MobFell`]). Its kill fact is keyed by its home
//! room's id and life, so the reward settles once wherever it died.
//! Bosses never cross.

use std::fmt;
use std::time::Duration;

use distributed_game::collide::{bounce, Trace};
use distributed_game::lease::{Hold, LeaseTimings};
use distributed_game::{Ctx, EntityId, Held, Lent, PlayerId, Ray, VerifiedPrincipal, ZoneSender};
use game_sim::arena::HALF;
use game_sim::mobpit::{parse_room, room_zone, DOOR_HALF, LASER_ENDS, LASER_MASK, ROOM_SIZE};

use super::{
    dist, pack_hp, step_toward, Killer, LaserHit, Mob, MobPit, MobState, PitEvent, PitMessage,
    BOSS_TIER, BOUNCES, RANGED_DAMAGE, RESPAWN_TICKS,
};

/// A visitor beats every 2/3 s and stays 6 s past its last renewal; an away
/// slot comes back 10 s after its last beat (ticks). celld holds back what a
/// room sends until what it stored is written, which takes seconds on a busy disk.
pub(super) const LEASE: LeaseTimings = LeaseTimings::new(20, 180, 300);
/// A mob follows a player who left at most this long (ticks, 5 s).
const FOLLOW_TICKS: u64 = 150;
/// ... and only if it was this close to where the player crossed (m).
const FOLLOW_REACH: f32 = 10.0;
/// A mob shot from the room next door goes after the shooter for at most
/// this long (ticks, 10 s: it may have the whole room to cross).
const AGGRO_TICKS: u64 = 300;
/// A visitor waits this long for the player it came after (ticks, 2 s;
/// the player's own handoff may land after the mob).
const FIND_TICKS: u64 = 60;
/// Visitors a room holds at once.
const MAX_GUESTS: usize = 4;
/// A visitor that gets nowhere this long (ticks, 3 s: it neither moved a
/// metre nor struck) gives up: chasing, it walks back to where it came in;
/// walking back, it goes home from where it stands. A player who stays
/// next door out of its reach (behind a pillar) would otherwise keep it,
/// and its empty home room, awake for good; one kiting it keeps it.
const STALL_TICKS: u64 = 90;
/// ... and no visit lasts longer than this (ticks, 60 s): then it goes
/// home from where it stands, so its home room can always sleep.
const VISIT_TICKS: u64 = 1800;

/// A player who left through a side this activation (recent ones only).
pub(super) struct Departed {
    pub player: PlayerId,
    pub principal: String,
    /// Room offset it went to.
    pub step: (i32, i32),
    /// Where it crossed (room-local).
    pub at: (f32, f32),
    pub tick: u64,
}

/// A mob on its way to where its target left.
pub(super) struct Follow {
    step: (i32, i32),
    /// The exit point, inside the room.
    pub exit: (f32, f32),
    principal: String,
    until: u64,
}

/// This room's mob, away in `to` (hidden here).
pub(super) struct Away {
    pub lent: Lent,
    /// Where it left (room-local): it comes back there.
    pub at: (f32, f32),
}

/// A visitor from room `from`.
pub(super) struct Visit {
    pub held: Held,
    /// Its id and life in its home room (its kill is keyed by them).
    pub home_id: u32,
    pub generation: u32,
    /// The side it came in through, towards its home room
    /// ([`home_side`]): with `home_id` it names the home room's copy.
    pub side: u8,
    chase: String,
    arrived: u64,
    /// Where it last got somewhere, and when ([`STALL_TICKS`]).
    mark: (f32, f32),
    busy: u64,
}

/// The side of this room facing the room next door at `step` (that room
/// minus this one): 1 east · 2 west · 3 north · 4 south · 0 not adjacent.
pub(super) fn home_side(step: (i32, i32)) -> u8 {
    match step {
        (1, 0) => 1,
        (-1, 0) => 2,
        (0, 1) => 3,
        (0, -1) => 4,
        _ => 0,
    }
}

/// What a following mob did this tick.
pub(super) enum Followed {
    Moving,
    AtExit,
    GaveUp,
}

/// The rest of a shot past one of the room's sides.
pub(super) struct Leg {
    /// Room offset of the room beyond.
    pub step: (i32, i32),
    /// Where it leaves this room, and how many surfaces it met before.
    exit: [f32; 3],
    met: usize,
    /// Where it crosses (that room's coordinates), its direction, the path
    /// and bounces it has left.
    at: [f32; 3],
    dir: [f32; 3],
    dist: f32,
    bounces: u8,
}

impl Leg {
    pub(super) fn message(
        &self,
        source: String,
        shot: u16,
        by: String,
        companion: u8,
        age: Duration,
    ) -> PitMessage {
        PitMessage::LaserLeg {
            source,
            shot,
            by,
            companion,
            x: self.at[0],
            y: self.at[1],
            z: self.at[2],
            dx: self.dir[0],
            dy: self.dir[1],
            dz: self.dir[2],
            dist: self.dist,
            bounces: self.bounces,
            age_ms: age.as_millis().min(u128::from(u16::MAX)) as u16,
        }
    }
}

/// A shot as those see it who watch this room. The room beyond shows the rest
/// of one that `leaves`.
pub(super) fn beam(
    shot: u16,
    by: String,
    from: [f32; 3],
    mut path: Vec<LaserHit>,
    end: [f32; 3],
    hit: Option<u32>,
    leaves: Option<&Leg>,
) -> PitEvent {
    let end = leaves.map_or(end, |leg| {
        path.truncate(leg.met);
        leg.exit
    });
    PitEvent::Beam {
        shot,
        by,
        x: from[0],
        y: from[1],
        z: from[2],
        path,
        end_x: end[0],
        end_y: end[1],
        end_z: end[2],
        hit,
    }
}

/// The first place the beam `origin` → `trace` crosses one of the room's
/// side lines going out, as a leg for the room beyond (`None`: it stayed
/// inside, or has nothing left).
pub(super) fn leaving_leg(
    origin: [f32; 3],
    trace: &Trace,
    range: f32,
    bounces: usize,
) -> Option<Leg> {
    let exit = trace.exit_box(origin, HALF)?;
    let left = range - exit.travelled;
    if left < 0.5 {
        return None;
    }
    let step = (exit.side[0], exit.side[1]);
    Some(Leg {
        step,
        exit: exit.point,
        met: exit.leg,
        at: [
            exit.point[0] - step.0 as f32 * ROOM_SIZE,
            exit.point[1] - step.1 as f32 * ROOM_SIZE,
            exit.point[2],
        ],
        dir: exit.dir,
        dist: left,
        bounces: bounces.saturating_sub(exit.leg).min(usize::from(u8::MAX)) as u8,
    })
}

/// Whether a mob of `radius` gets through the side toward `step` at
/// `along` (room-local, along the side): anywhere on an open side, within
/// the doorway otherwise.
fn passable(open: u8, step: (i32, i32), along: f32, radius: f32) -> bool {
    let bit = match step {
        (1, 0) => 1,
        (-1, 0) => 2,
        (0, 1) => 4,
        _ => 8,
    };
    open & bit != 0 || along.abs() <= DOOR_HALF - radius
}

/// One tick of a mob whose target is gone: follow it to its exit (or, a
/// visitor, wait a moment for the player it came after).
pub(super) fn follow_step(m: &mut Mob, radius: f32, stride: f32, tick: u64) -> Followed {
    let Some(f) = &m.follow else {
        return match &m.visit {
            Some(v) if tick < v.arrived + FIND_TICKS => Followed::Moving,
            _ => Followed::GaveUp,
        };
    };
    if tick > f.until {
        m.follow = None;
        return Followed::GaveUp;
    }
    let (ex, ey) = f.exit;
    m.face = step_toward(&mut m.x, &mut m.y, ex, ey, stride);
    if dist((m.x, m.y), (ex, ey)) < 0.3 + radius * 0.1 {
        Followed::AtExit
    } else {
        Followed::Moving
    }
}

impl MobPit {
    /// Mobs whose target just left through a side follow it (if they were
    /// near and fit through there); visitors find the player they came
    /// after.
    pub(super) fn pick_follows(&mut self, tick: u64, living: &[(PlayerId, f32, f32)]) {
        let open = self.movement.open();
        for m in &mut self.mobs {
            if m.away.is_some() || m.state == MobState::Dead {
                continue;
            }
            let lost = m
                .target
                .is_none_or(|t| !living.iter().any(|(id, _, _)| *id == t));
            if !lost {
                continue;
            }
            if let Some(v) = &m.visit {
                if tick < v.arrived + FIND_TICKS {
                    let chase = v.chase.clone();
                    m.target = self
                        .players
                        .iter()
                        .find(|(id, p)| {
                            p.principal == chase && living.iter().any(|(l, _, _)| l == *id)
                        })
                        .map(|(id, _)| *id);
                    if m.target.is_some() {
                        m.state = MobState::Chase;
                    }
                }
                continue;
            }
            // A boss and an arena's own mobs never leave their room.
            if m.follow.is_some()
                || m.tier == BOSS_TIER
                || m.state != MobState::Chase
                || (self.encounter.arena && !m.guest)
            {
                continue;
            }
            let Some(d) = m
                .target
                .and_then(|t| self.departed.iter().find(|d| d.player == t))
            else {
                continue;
            };
            let radius = super::tier_stats(m.tier).3;
            let lim = HALF - radius;
            let exit = (d.at.0.clamp(-lim, lim), d.at.1.clamp(-lim, lim));
            let along = if d.step.0 != 0 { exit.1 } else { exit.0 };
            if dist((m.x, m.y), exit) > FOLLOW_REACH || !passable(open, d.step, along, radius) {
                continue;
            }
            m.follow = Some(Follow {
                step: d.step,
                exit,
                principal: d.principal.clone(),
                until: d.tick + FOLLOW_TICKS,
            });
            m.target = None;
        }
    }

    /// Mob `i` reached the exit its target left by: it crosses (its slot
    /// goes away here; the room beyond takes it as a visitor).
    pub(super) fn start_crossing(&mut self, ctx: &mut Ctx<'_, Self>, i: usize) {
        let Some(f) = self.mobs[i].follow.take() else {
            return;
        };
        let transfer = self.transfers.next(ctx.boot_epoch());
        let (rx, ry) = self.room.room;
        let to = room_zone((rx + f.step.0, ry + f.step.1));
        let m = &mut self.mobs[i];
        let radius = super::tier_stats(m.tier).3;
        let lim = HALF - radius;
        // The same world point, just inside the room beyond.
        let x = (m.x - f.step.0 as f32 * ROOM_SIZE).clamp(-lim, lim);
        let y = (m.y - f.step.1 as f32 * ROOM_SIZE).clamp(-lim, lim);
        let message = PitMessage::MobArrive {
            transfer,
            home_id: m.id.get(),
            generation: m.generation,
            tier: m.tier,
            hp: m.hp.max(1) as u32,
            x,
            y,
            chase: f.principal,
        };
        m.away = Some(Away {
            lent: LEASE.lend(to.clone(), transfer, ctx.tick()),
            at: (m.x, m.y),
        });
        m.state = MobState::Dead;
        m.respawn_at = u64::MAX;
        m.target = None;
        ctx.send_zone(&to, &message);
    }

    /// Visitor `i` is back where it came in: it goes home.
    pub(super) fn visitor_home(&mut self, ctx: &mut Ctx<'_, Self>, i: usize) {
        let m = &mut self.mobs[i];
        let Some(v) = m.visit.take() else {
            return;
        };
        let hp = m.hp.max(1) as u32;
        free(m);
        ctx.send_zone(
            v.held.from(),
            &PitMessage::MobHome {
                transfer: v.held.transfer(),
                hp,
            },
        );
    }

    /// Mob `i` was just killed: a visitor tells its home.
    pub(super) fn visitor_fell(&mut self, ctx: &mut Ctx<'_, Self>, i: usize) {
        let m = &mut self.mobs[i];
        let Some(v) = m.visit.take() else {
            return;
        };
        free(m);
        ctx.send_zone(
            v.held.from(),
            &PitMessage::MobFell {
                transfer: v.held.transfer(),
            },
        );
    }

    /// Each tick: visitors beat and lapse, and are sent back when their
    /// visit is over; away slots past their grace come back, old
    /// departures are forgotten.
    pub(super) fn keep_crossings(&mut self, ctx: &mut Ctx<'_, Self>) {
        let tick = ctx.tick();
        self.departed.retain(|d| tick <= d.tick + FOLLOW_TICKS);
        let mut beats = Vec::new();
        let mut over = Vec::new();
        for (i, m) in self.mobs.iter_mut().enumerate() {
            if let Some(v) = &mut m.visit {
                if dist((m.x, m.y), v.mark) > 1.0 || m.state == MobState::Windup {
                    (v.mark, v.busy) = ((m.x, m.y), tick);
                }
                let stalled = tick.saturating_sub(v.busy);
                if tick.saturating_sub(v.arrived) > VISIT_TICKS
                    || (stalled > STALL_TICKS && m.state == MobState::Return)
                {
                    over.push(i);
                } else if stalled > STALL_TICKS && m.state != MobState::Dead {
                    // Chasing (or waiting) and getting nowhere: back.
                    m.state = MobState::Return;
                    m.target = None;
                    v.busy = tick;
                }
                match v.held.poll(tick) {
                    Hold::Held => {}
                    Hold::Beat => beats.push((v.held.from().to_string(), v.held.transfer())),
                    Hold::Lapsed => {
                        // Its home did not renew it: it may have taken it back.
                        m.visit = None;
                        free(m);
                        continue;
                    }
                }
            }
            if m.away.as_ref().is_some_and(|a| a.lent.overdue(tick)) {
                come_back(m);
                m.refresh_support(&self.landscape, self.movement.ground());
            }
        }
        for (to, transfer) in beats {
            ctx.send_zone(&to, &PitMessage::MobBeat { transfer });
        }
        for i in over {
            self.visitor_home(ctx, i);
        }
    }

    /// The crossings in flight, if any ([`Zone::pending_work`](distributed_game::Zone::pending_work)).
    pub(super) fn crossings(&self) -> Option<Crossings<'_>> {
        let busy = !self.departed.is_empty()
            || self
                .mobs
                .iter()
                .any(|m| m.follow.is_some() || m.away.is_some() || m.visit.is_some());
        busy.then_some(Crossings(self))
    }

    /// A message from a room next door (anything else is ignored).
    pub(super) fn take_next_door(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        from: &ZoneSender,
        message: PitMessage,
    ) {
        let (rx, ry) = self.room.room;
        let Some((fx, fy)) = parse_room(&from.zone) else {
            return;
        };
        if rx.abs_diff(fx) + ry.abs_diff(fy) != 1 {
            return;
        }
        let tick = ctx.tick();
        match message {
            PitMessage::GunLeg(leg) => self.receive_round(ctx, from, leg),
            PitMessage::Blow(blow) => self.receive_blow(from, (fx - rx, fy - ry), blow),
            PitMessage::LaserLeg {
                source,
                shot,
                by,
                companion,
                x,
                y,
                z,
                dx,
                dy,
                dz,
                dist,
                bounces,
                age_ms,
            } => {
                let Some(principal) = from.principal.clone() else {
                    return;
                };
                // It comes in through the side shared with the sender, inward.
                let step = (rx - fx, ry - fy);
                let (across, along, inward) = if step.0 != 0 {
                    (x * step.0 as f32, y, dx * step.0 as f32)
                } else {
                    (y * step.1 as f32, x, dy * step.1 as f32)
                };
                let finite = [x, y, z, dx, dy, dz, dist].iter().all(|v| v.is_finite());
                if !finite
                    || parse_room(&source).is_none()
                    || (across + HALF).abs() > 0.6
                    || along.abs() > HALF + 0.1
                    || inward <= 0.0
                {
                    return;
                }
                self.resolve_leg(
                    ctx,
                    principal,
                    (fx - rx, fy - ry),
                    source,
                    shot,
                    by,
                    companion,
                    [x, y, z],
                    [dx, dy, dz],
                    dist.min(super::RANGE),
                    bounces.min(BOUNCES as u8),
                    age_ms,
                );
            }
            PitMessage::MobArrive {
                transfer,
                home_id,
                generation,
                tier,
                hp,
                x,
                y,
                chase,
            } => {
                if self.visitor(&from.zone, transfer).is_some() {
                    return;
                }
                let slot = self
                    .mobs
                    .iter()
                    .position(|m| m.guest && m.visit.is_none() && m.state == MobState::Dead);
                let guests = self.mobs.iter().filter(|m| m.guest).count();
                if tier == BOSS_TIER
                    || !(x.is_finite() && y.is_finite())
                    || (slot.is_none() && guests >= MAX_GUESTS)
                {
                    ctx.send_zone(&from.zone, &PitMessage::MobRecall { transfer });
                    return;
                }
                self.landscape.advance(ctx);
                let i = slot.unwrap_or_else(|| {
                    let id = EntityId(self.mobs.len() as u32 + 1);
                    self.mobs.push(guest_slot(id));
                    self.mobs.len() - 1
                });
                let target = self
                    .players
                    .iter()
                    .find(|(_, p)| p.principal == chase)
                    .map(|(id, _)| *id);
                let max = pack_hp(tier, self.world.hood_tier, &self.pack);
                let radius = super::tier_stats(tier).3;
                let lim = HALF - radius;
                let (x, y) = (x.clamp(-lim, lim), y.clamp(-lim, lim));
                let m = &mut self.mobs[i];
                m.tier = tier;
                m.hp = (hp as i32).clamp(1, max.max(1));
                (m.x, m.y) = (x, y);
                m.settle_horizontal(ctx.colliders(), radius);
                let (x, y) = (m.x, m.y);
                m.home = (x, y);
                m.wander = (x, y);
                m.refresh_support(&self.landscape, self.movement.ground());
                m.face = (-y).atan2(-x);
                m.state = MobState::Chase;
                m.target = target;
                m.way = Default::default();
                m.timer = 0;
                m.visit = Some(Visit {
                    held: LEASE.hold(from.zone.clone(), transfer, tick),
                    home_id,
                    generation,
                    side: home_side((fx - rx, fy - ry)),
                    chase,
                    arrived: tick,
                    mark: (x, y),
                    busy: tick,
                });
            }
            PitMessage::MobBeat { transfer } => {
                let reply = match self.away_mob(&from.zone, transfer) {
                    Some(m) => {
                        if let Some(a) = &mut m.away {
                            a.lent.heard(tick);
                        }
                        PitMessage::MobLease { transfer }
                    }
                    None => PitMessage::MobRecall { transfer },
                };
                ctx.send_zone(&from.zone, &reply);
            }
            PitMessage::MobLease { transfer } => {
                if let Some(v) = self.visitor(&from.zone, transfer) {
                    v.held.renew(tick);
                }
            }
            PitMessage::MobRecall { transfer } => {
                self.landscape.advance(ctx);
                for m in &mut self.mobs {
                    if m.visit
                        .as_ref()
                        .is_some_and(|v| v.held.is(&from.zone, transfer))
                    {
                        m.visit = None;
                        free(m);
                    }
                    if m.away
                        .as_ref()
                        .is_some_and(|a| a.lent.is(&from.zone, transfer))
                    {
                        come_back(m);
                        m.refresh_support(&self.landscape, self.movement.ground());
                    }
                }
            }
            PitMessage::MobHome { transfer, hp } => {
                self.landscape.advance(ctx);
                if let Some(m) = self.away_mob(&from.zone, transfer) {
                    come_back(m);
                    m.hp = m.hp.min(hp as i32).max(1);
                    self.refresh_mob_supports();
                }
            }
            PitMessage::MobFell { transfer } => {
                if let Some(m) = self.away_mob(&from.zone, transfer) {
                    m.away = None;
                    m.hp = 0;
                    m.state = MobState::Dead;
                    m.respawn_at = tick + RESPAWN_TICKS;
                }
            }
            _ => {}
        }
    }

    fn visitor(&mut self, from: &str, transfer: u64) -> Option<&mut Visit> {
        self.mobs
            .iter_mut()
            .find_map(|m| m.visit.as_mut().filter(|v| v.held.is(from, transfer)))
    }

    fn away_mob(&mut self, to: &str, transfer: u64) -> Option<&mut Mob> {
        self.mobs
            .iter_mut()
            .find(|m| m.away.as_ref().is_some_and(|a| a.lent.is(to, transfer)))
    }

    /// The rest of a shot from next door, as old as the shooter's view: it
    /// may hit a mob here (credited to the shooter) or carry on again.
    #[allow(clippy::too_many_arguments)]
    fn resolve_leg(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        principal: VerifiedPrincipal,
        back: (i32, i32),
        source: String,
        shot: u16,
        by: String,
        companion: u8,
        at: [f32; 3],
        dir: [f32; 3],
        dist: f32,
        bounces: u8,
        age_ms: u16,
    ) {
        let (time, oldest) = {
            let rewind = ctx.rewind();
            let Some(latest) = rewind.latest().map(|f| f.time()) else {
                return;
            };
            let oldest = rewind.oldest().map_or(latest, |f| f.time());
            (
                latest.saturating_sub(Duration::from_millis(age_ms.into())),
                oldest,
            )
        };
        let time = time.max(oldest);
        // Just inside the shared side (a wall face there would turn it back).
        let start = [
            at[0] + dir[0] * 0.01,
            at[1] + dir[1] * 0.01,
            at[2] + dir[2] * 0.01,
        ];
        let ray = Ray::new(start, dir, dist).mask(LASER_MASK);
        let mut trace = {
            let mobs = &self.mobs;
            bounce(ray, usize::from(bounces), |leg| {
                ctx.raycast_where(time, leg, |id| {
                    mobs.get(id as usize - 1)
                        .is_some_and(|m| m.state != MobState::Dead)
                })
            })
        };
        trace.stop_at(ctx.colliders(), LASER_ENDS);
        let target = trace.hits.first().map_or(trace.end, |h| h.point);
        self.landscape.laser(at, target, &self.movement);
        let hit = trace.entity();
        let killer = Killer::Next {
            principal: principal.clone(),
            source: source.clone(),
            name: by.clone(),
            companion,
        };
        if hit.is_none() && !self.hit_street(ctx, trace.end, 2) {
            if let Some(ruin) = self.ruin.as_mut() {
                let last = trace.hits.len().checked_sub(2).map(|i| trace.hits[i].point);
                ruin.shot(
                    killer.clone(),
                    last.unwrap_or(start),
                    trace.end,
                    super::ruin::LASER,
                );
            }
        }
        let leaves = if hit.is_none() {
            leaving_leg(start, &trace, dist, usize::from(bounces))
        } else {
            None
        };
        let path = trace
            .hits
            .iter()
            .map(|h| LaserHit {
                x: h.point[0],
                y: h.point[1],
                z: h.point[2],
                nx: h.normal[0],
                ny: h.normal[1],
                nz: h.normal[2],
            })
            .collect();
        let seen = beam(shot, by.clone(), at, path, trace.end, hit, leaves.as_ref());
        ctx.broadcast(&seen);
        if let Some(id) = hit {
            self.hurt_mob(ctx, killer, id as usize - 1, RANGED_DAMAGE);
            self.aggro_across(id as usize - 1, back, principal.as_str(), at, ctx.tick());
        }
        if let Some(leg) = leaves {
            let (rx, ry) = self.room.room;
            let to = room_zone((rx + leg.step.0, ry + leg.step.1));
            let age = Duration::from_millis(age_ms.into());
            ctx.send_zone_as(
                &principal,
                &to,
                &leg.message(source, shot, by, companion, age),
            );
        }
    }
}

impl MobPit {
    /// Mob `i` was shot from the room toward `step` (the beam came in at
    /// `at`): unless it is busy with a player here, it goes after the
    /// shooter, out where the beam came in and across. Bosses and
    /// visitors stay.
    fn aggro_across(
        &mut self,
        i: usize,
        step: (i32, i32),
        principal: &str,
        at: [f32; 3],
        tick: u64,
    ) {
        let open = self.movement.open();
        let players = &self.players;
        let Some(m) = self.mobs.get_mut(i) else {
            return;
        };
        let busy = m
            .target
            .is_some_and(|t| players.get(&t).is_some_and(|p| p.dead_until.is_none()));
        if busy
            || m.tier == BOSS_TIER
            || m.state == MobState::Dead
            || m.visit.is_some()
            || m.away.is_some()
            || m.follow.is_some()
        {
            return;
        }
        let radius = super::tier_stats(m.tier).3;
        let lim = HALF - radius;
        let mut along = if step.0 != 0 { at[1] } else { at[0] }.clamp(-lim, lim);
        if !passable(open, step, along, radius) {
            let gap = (DOOR_HALF - radius).max(0.0);
            along = along.clamp(-gap, gap);
        }
        let exit = if step.0 != 0 {
            (step.0 as f32 * lim, along)
        } else {
            (along, step.1 as f32 * lim)
        };
        m.follow = Some(Follow {
            step,
            exit,
            principal: principal.to_string(),
            until: tick + AGGRO_TICKS,
        });
        m.state = MobState::Chase;
        m.target = None;
        m.timer = 0;
    }
}

/// A room's crossings in flight, described mob by mob (what keeps it
/// ticking with nobody there): who each follows and into which room, where
/// each away mob is, where each visitor is from, whom it chases and how
/// long it has stayed, and the recent departures with their age (ticks).
pub(super) struct Crossings<'a>(&'a MobPit);

impl fmt::Display for Crossings<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pit = self.0;
        let tick = pit.tick;
        let (rx, ry) = pit.room.room;
        let mut sep = "";
        let mut item = |f: &mut fmt::Formatter<'_>, args: fmt::Arguments<'_>| {
            let r = write!(f, "{sep}{args}");
            sep = "; ";
            r
        };
        for m in &pit.mobs {
            let id = m.id.get();
            if let Some(o) = &m.follow {
                let to = room_zone((rx + o.step.0, ry + o.step.1));
                let left = o.until.saturating_sub(tick);
                item(
                    f,
                    format_args!(
                        "mob {id} follows {} to {to} ({left} ticks left)",
                        o.principal
                    ),
                )?;
            }
            if let Some(a) = &m.away {
                item(f, format_args!("mob {id} away in {}", a.lent.to()))?;
            }
            if let Some(v) = &m.visit {
                let here = m
                    .target
                    .and_then(|t| pit.players.get(&t))
                    .map(|p| p.principal.as_str());
                item(
                    f,
                    format_args!(
                        "mob {id} visits from {} chasing {} ({:?}, target {}, {} ticks)",
                        v.held.from(),
                        v.chase,
                        m.state,
                        here.unwrap_or("none"),
                        tick.saturating_sub(v.arrived),
                    ),
                )?;
            }
        }
        for d in &pit.departed {
            let to = room_zone((rx + d.step.0, ry + d.step.1));
            let age = tick.saturating_sub(d.tick);
            item(
                f,
                format_args!("{} left to {to} {age} ticks ago", d.principal),
            )?;
        }
        Ok(())
    }
}

/// An empty guest slot (beyond the room's own mobs).
fn guest_slot(id: EntityId) -> Mob {
    Mob {
        id,
        tier: 1,
        home: (0.0, 0.0),
        x: 0.0,
        y: 0.0,
        support: game_sim::mobpit::living::MobSupport::default(),
        contact: None,
        face: 0.0,
        hp: 0,
        state: MobState::Dead,
        timer: 0,
        target: None,
        generation: 0,
        respawn_at: u64::MAX,
        wander: (0.0, 0.0),
        difficulty: 0,
        hp_pct: 100,
        guest: true,
        visit: None,
        away: None,
        follow: None,
        way: Default::default(),
        thrown: [0.; 2],
    }
}

/// A guest slot gives its visitor up.
fn free(m: &mut Mob) {
    m.state = MobState::Dead;
    m.hp = 0;
    m.target = None;
    m.follow = None;
    m.respawn_at = u64::MAX;
}

/// An away slot's mob is back home, where it left, calm.
fn come_back(m: &mut Mob) {
    if let Some(a) = m.away.take() {
        (m.x, m.y) = a.at;
        m.state = MobState::Return;
        m.respawn_at = 0;
        m.target = None;
        m.follow = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::{RayHit, Target};

    fn trace(hits: &[[f32; 3]], end: [f32; 3]) -> Trace {
        Trace {
            hits: hits
                .iter()
                .map(|&point| RayHit {
                    target: Target::Static(0),
                    distance: 0.0,
                    point,
                    normal: [-1.0, 0.0, 0.0],
                })
                .collect(),
            end,
        }
    }

    #[test]
    fn a_leg_that_ends_on_the_wall_line_does_not_leave() {
        // Stopped at the east wall (or its barrier): stays in the room.
        let stopped = trace(&[[HALF, 8.0, 3.0]], [HALF, 8.0, 3.0]);
        assert!(leaving_leg([0.0, 8.0, 1.5], &stopped, 100.0, 4).is_none());
        // A hair short of the line still in floating point: stays too.
        let short = trace(&[[HALF - 1e-5, 8.0, 3.0]], [HALF - 1e-5, 8.0, 3.0]);
        assert!(leaving_leg([0.0, 8.0, 1.5], &short, 100.0, 4).is_none());
        // Through the doorway and on: the room beyond takes the rest.
        let through = trace(&[], [60.0, 0.0, 1.5]);
        let leg = leaving_leg([0.0, 0.0, 1.5], &through, 100.0, 4).expect("leaves east");
        assert_eq!(leg.step, (1, 0));
        assert!(
            (leg.at[0] + HALF).abs() < 1e-3,
            "enters at the west line next door"
        );
    }
}
