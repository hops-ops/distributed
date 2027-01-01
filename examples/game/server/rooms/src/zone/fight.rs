//! Coppercross pedestrians stay on their regular routes until an actual
//! contact. Focus is local to the camera. A provoked person pursues in the
//! world, even if the player looks away or hits somebody else. Only a live
//! animation borrows the two skeletons and their displacement.
mod crowd;
mod footing;
mod motion;
mod runout;

use super::*;
use footing::Footing;
use game_sim::mobpit::{
    fight::{Command, KNOCKDOWN_TICKS, STUMBLE_TICKS},
    living,
    sparring::{Action, Clothesline, Fighter, StreetMemory, GRAB, HEAVY, LIGHT, MODIFIER},
    street::crowd::Walk,
};
use motion::Motion;
use runout::Runout;

/// The ordinary street clock already describes every uninvolved walker.
/// Only people off their route need a row. Their one-based slot is stable
/// across focus changes, spectator joins, pursuit and the walk back.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "fight", id = 12, global)]
pub struct FightView {
    pub owner: u32,
    pub rival: u16,
    pub action: u16,
    /// The pedestrian is swinging. The player still owns their movement.
    pub mobile: bool,
    /// The pedestrian runs free after a whip, then catches their fall.
    pub running: bool,
    /// Catches a forward fall after a whip or a running hit from behind.
    pub stumble: u8,
    pub knockdown: u8,
    pub hp: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub vx: f32,
    pub vy: f32,
    pub face: f32,
    /// Paired animation basis and the other actor's simultaneous position.
    pub yaw: f32,
    pub px: f32,
    pub py: f32,
    pub pz: f32,
    pub playback: Vec<u8>,
}

const BUSY: u8 = 1;
const DISTANCE: u8 = 2;
const FOOTING: u8 = 3;
const OCCUPIED: u8 = 4;
const NO_LANDING: u8 = 5;
const ATTACK: u16 = LIGHT | HEAVY | GRAB;
const RADIUS: f32 = 0.28;
const HZ: f32 = 30.;
const DISENGAGE: u8 = 90;

fn position(p: &Player) -> [f32; 3] {
    [p.state.x, p.state.y, p.state.z]
}

fn available(p: &Player) -> bool {
    let s = p.state;
    !p.leaving
        && p.dead_until.is_none()
        && s.drive == 0
        && s.grounded()
        && s.dash == 0
        && s.travel & (living::MODE | living::FLYING | living::USING) == living::FOOT
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn wrap(angle: f32) -> f32 {
    angle.sin().atan2(angle.cos())
}

enum Opening {
    Attack {
        keys: u16,
        velocity: Option<[f32; 2]>,
        opener: Option<u16>,
        follow: Option<(u16, f32)>,
    },
    Reply(Action),
}

/// Once released, the same walker finishes either a breakfall on their
/// back or a forward fall onto both hands. The runner is already free.
#[derive(Clone, Copy)]
struct Knockdown {
    age: u8,
    forward: bool,
}

impl Knockdown {
    fn advance(&mut self, held: bool) -> bool {
        if !held || self.age < 22 {
            self.age += 1;
        }
        self.age
            < if self.forward {
                STUMBLE_TICKS
            } else {
                KNOCKDOWN_TICKS
            }
    }
}

struct Resident {
    at: [f32; 3],
    velocity: [f32; 2],
    face: f32,
    target: Option<PlayerId>,
    owner: u32,
    hp: u8,
    away: u8,
    side: i8,
    memory: StreetMemory,
    next: u64,
    motion: Option<Motion>,
    run: Option<Runout>,
    knockdown: Option<Knockdown>,
    aside: Option<[f32; 2]>,
}

impl Resident {
    fn new(w: Walk) -> Self {
        Self {
            at: [w.x, w.y, 0.],
            velocity: [w.vx, w.vy],
            face: w.yaw,
            target: None,
            owner: 0,
            hp: 100,
            away: 0,
            side: 0,
            memory: StreetMemory::default(),
            next: 0,
            motion: None,
            run: None,
            knockdown: None,
            aside: None,
        }
    }

    fn release(&mut self) {
        self.target = None;
        self.owner = 0;
        self.motion = None;
        self.run = None;
        self.side = 0;
        self.aside = None;
        self.memory = StreetMemory::default();
        self.away = 0;
        self.velocity = [0.; 2];
    }

    fn view(&self, i: usize) -> FightView {
        let [x, y, z] = self.at;
        let [vx, vy] = self.velocity;
        let motion = self.motion.as_ref();
        let [px, py, pz] = motion.map_or([0.; 3], |m| m.player);
        FightView {
            owner: self.owner,
            rival: i as u16 + 1,
            action: motion.map_or(0, |m| m.id),
            mobile: motion.is_some_and(|m| m.mobile),
            running: self.run.as_ref().is_some_and(|run| run.stumble == 0),
            stumble: self
                .knockdown
                .filter(|k| k.forward)
                .map_or_else(|| self.run.as_ref().map_or(0, |run| run.stumble), |k| k.age),
            knockdown: self.knockdown.filter(|k| !k.forward).map_or(0, |k| k.age),
            hp: self.hp,
            x,
            y,
            z,
            vx,
            vy,
            face: self.face,
            yaw: motion.map_or(self.face, |m| m.yaw),
            px,
            py,
            pz,
            playback: motion.map_or_else(Vec::new, |m| m.playback.encode()),
        }
    }

    fn walk(&mut self, floor: &Footing<'_>, goal: [f32; 2], speed: f32) {
        let [x, y, _] = self.at;
        self.at = floor.steer(self.at, goal, speed, 1. / HZ, RADIUS, &mut self.side);
        self.velocity = [(self.at[0] - x) * HZ, (self.at[1] - y) * HZ];
    }
}

struct Recent {
    fighter: Fighter,
    tick: u64,
    // A strike can finish between a press and delivery of its Play
    // frame. Only that action and that resident can take the late link.
    link: Option<(u16, usize)>,
}

#[derive(Default)]
pub(super) struct Fights {
    serial: u16,
    /// Position of each ambient route this tick and whether traffic
    /// currently owns its fall. Never look up a walker by screen order.
    routes: Vec<(Walk, bool)>,
    people: BTreeMap<usize, Resident>,
    attempts: BTreeMap<PlayerId, (usize, Opening)>,
    recent: BTreeMap<PlayerId, Recent>,
}

impl Fights {
    pub fn off_route(&self, i: usize) -> bool {
        self.people.contains_key(&i)
    }

    /// Cars, the cab's brakes and the interaction tests all see one person.
    pub fn walker(&mut self, i: usize, route: Walk, fallen: bool) -> Walk {
        if i == self.routes.len() {
            self.routes.push((route, fallen));
        } else {
            self.routes[i] = (route, fallen);
        }
        let Some(r) = self.people.get(&i) else {
            return route;
        };
        Walk {
            x: r.at[0],
            y: r.at[1],
            vx: r.velocity[0],
            vy: r.velocity[1],
            yaw: r.face,
        }
    }

    pub fn struck(&mut self, i: usize) {
        self.routes[i].1 = true;
        if let Some(r) = self.people.get_mut(&i) {
            r.knockdown = None;
            r.release();
        }
    }

    pub fn planted(&self, id: PlayerId) -> bool {
        self.people
            .values()
            .any(|r| r.target == Some(id) && r.motion.as_ref().is_some_and(|m| !m.mobile))
    }

    fn engaged(&self, id: PlayerId) -> bool {
        self.people
            .values()
            .any(|r| r.target == Some(id) && r.motion.is_some())
    }

    pub fn hostile(&self, id: PlayerId) -> bool {
        self.people.values().any(|r| r.target == Some(id))
    }

    pub fn remove(&mut self, id: PlayerId) {
        self.attempts.remove(&id);
        self.recent.remove(&id);
        for r in self.people.values_mut().filter(|r| r.target == Some(id)) {
            r.release();
        }
    }

    pub fn replicate(&self, out: &mut WorldView) {
        for (&i, resident) in &self.people {
            out.add(0x30000 + i as u32, &resident.view(i));
        }
    }

    /// The motor and a new target can both replace a follow-through.
    /// The room checks its own replay, never a client-supplied time.
    pub fn resume(&mut self, id: PlayerId, tick: u64) {
        if let Some((&slot, r)) = self
            .people
            .iter_mut()
            .find(|(_, r)| r.target == Some(id) && r.motion.as_ref().is_some_and(Motion::can_leave))
        {
            let m = r.motion.take().unwrap();
            Self::finish(&mut self.recent, slot, r, id, m, tick);
        }
    }

    fn finish(
        recent: &mut BTreeMap<PlayerId, Recent>,
        slot: usize,
        r: &mut Resident,
        id: PlayerId,
        m: Motion,
        tick: u64,
    ) {
        let last = m.bout.feedback;
        let standing = r.hp != 0
            && m.can_leave()
            && last.who == 0
            && matches!(
                last.action,
                Action::Jab | Action::Cross | Action::Hook | Action::BodyShot | Action::Uppercut
            );
        recent.insert(
            id,
            Recent {
                fighter: m.bout.players[0],
                tick,
                link: standing.then_some((m.id, slot)),
            },
        );
        m.release(r);
        if r.hp == 0 {
            r.release();
            r.next = tick + 135;
        } else {
            r.memory = m.bout.street_memory();
            r.next = tick + 15 + u64::from(r.memory.responses % 3) * 4;
        }
    }

    pub fn request(&mut self, id: PlayerId, cmd: Command, seq: u32, tick: u64, velocity: [f32; 2]) {
        match cmd {
            Command::Follow { opener, keys, yaw } => {
                // The opener and its single follow-up may be drained
                // together or on separate ticks. Neither can name a new
                // action after that action has received a Play frame.
                if let Some((
                    _,
                    Opening::Attack {
                        opener: Some(token),
                        follow,
                        ..
                    },
                )) = self.attempts.get_mut(&id)
                {
                    if *token == opener {
                        follow.get_or_insert((keys, yaw));
                    }
                } else if let Some(m) = self
                    .people
                    .values_mut()
                    .filter(|r| r.target == Some(id))
                    .filter_map(|r| r.motion.as_mut())
                    .find(|m| m.opener == Some(opener))
                {
                    m.follow(tick, keys, yaw);
                }
            }
            Command::Play { action, keys, yaw } => {
                if let Some(m) = self
                    .people
                    .values_mut()
                    .filter(|r| r.target == Some(id))
                    .filter_map(|r| r.motion.as_mut())
                    .find(|m| m.id == action)
                {
                    m.receive(tick, keys, yaw);
                } else if keys & ATTACK != 0 && !self.engaged(id) {
                    // Normal admission rechecks health, ownership, reach and
                    // obstructions. Never replay a throw or retarget a tap.
                    if let Some(prev) = self.recent.get_mut(&id) {
                        if let Some((_, slot)) = prev.link.filter(|&(last, _)| {
                            action == last && tick.saturating_sub(prev.tick) <= 6
                        }) {
                            prev.link = None;
                            if self.people.get(&slot).is_some_and(|r| r.target == Some(id)) {
                                self.attempts.entry(id).or_insert((
                                    slot,
                                    Opening::Attack {
                                        keys,
                                        velocity: None,
                                        opener: None,
                                        follow: None,
                                    },
                                ));
                            }
                        }
                    }
                }
            }
            Command::Attempt {
                target,
                keys,
                running,
            } => {
                let i = usize::from(target) - 1;
                let opener = (!running && keys & ATTACK != 0).then_some((seq % 65535 + 1) as u16);
                if keys & ATTACK != 0 {
                    self.resume(id, tick);
                }
                if let Some(m) = self
                    .people
                    .get_mut(&i)
                    .filter(|r| r.target == Some(id))
                    .and_then(|r| r.motion.as_mut())
                    .filter(|m| m.mobile)
                {
                    // This person started winding up while the press was
                    // in transit. Recheck actual reach at the response.
                    m.receive(tick, keys, m.yaw);
                    m.opener = opener;
                } else if !self.planted(id) {
                    self.attempts.entry(id).or_insert((
                        i,
                        Opening::Attack {
                            keys,
                            velocity: running.then_some(velocity),
                            opener,
                            follow: None,
                        },
                    ));
                }
            }
        }
    }

    fn begin(
        &mut self,
        pit: &mut MobPit,
        ctx: &Ctx<'_, MobPit>,
        id: PlayerId,
        i: usize,
        opening: Opening,
    ) -> Result<(), u8> {
        let (keys, velocity, reply, opener, follow) = match opening {
            Opening::Attack {
                keys,
                velocity,
                opener,
                follow,
            } => (keys, velocity, None, opener, follow),
            Opening::Reply(action) => (0, None, Some(action), None, None),
        };
        let &(w, false) = self.routes.get(i).ok_or(DISTANCE)? else {
            return Err(BUSY);
        };
        let p = pit.players.get(&id).ok_or(BUSY)?;
        if !available(p)
            || p.swing_cd > 0
            || p.shot_anim > 0
            || p.hands.visible() != 0
            || self.planted(id)
            || ((reply.is_some() || keys & ATTACK == 0) && self.engaged(id))
        {
            return Err(BUSY);
        }
        let current = self.people.get(&i);
        if current.is_some_and(|r| r.hp == 0 || r.target.is_some_and(|other| other != id)) {
            return Err(OCCUPIED);
        }
        if current.is_some_and(|r| {
            r.knockdown.is_some() || r.run.as_ref().is_some_and(|run| run.stumble != 0)
        }) {
            return Err(BUSY);
        }
        // A guard or dodge is never an attack on an innocent bystander.
        if reply.is_none() && keys & ATTACK == 0 && !current.is_some_and(|r| r.target == Some(id)) {
            return Err(BUSY);
        }
        let from = position(p);
        let to = current.map_or([w.x, w.y, 0.], |r| r.at);
        let gap = distance(from, to);
        let reach = if keys & MODIFIER != 0 && keys & GRAB != 0 {
            1.55
        } else {
            1.38
        };
        let max_gap = if velocity.is_some() {
            f32::from(Clothesline::MAX_GAP) * 0.001
        } else {
            reach
        };
        if gap > max_gap || (from[2] - to[2]).abs() > 0.32 {
            return Err(DISTANCE);
        }
        let cars: Vec<_> = pit
            .players
            .values()
            .filter_map(|p| Vehicle::of(p.state))
            .collect();
        let reserved = self.reserved(pit);
        let ground = Footing::new(&pit.movement, ctx.colliders(), &cars);
        let floor = ground.avoiding(id, &reserved);
        if !floor.connect(from, to, 0.22) {
            return Err(FOOTING);
        }
        let yaw = if gap > 0.01 {
            (to[1] - from[1]).atan2(to[0] - from[0])
        } else {
            pit.players[&id].face
        };
        // Only the authority can upgrade a light strike to a running
        // attack. In a narrow passage it falls back to a jab in reach.
        let pass = velocity.and_then(|v| {
            let run = motion::lane(from, v, &floor, to, gap, yaw)?;
            // An overtaken walker keeps facing down the road. Do not
            // swivel them around to receive a frontal hit.
            let facing = current.map_or(w.yaw, |r| r.face);
            Some(if (facing - yaw).cos() > 0.18 {
                run.rear()
            } else {
                run
            })
        });
        if velocity.is_some() && pass.is_none() && gap > 1.09 {
            return Err(DISTANCE);
        }
        let tick = ctx.tick();
        // A valid strike or grab on another person can interrupt an
        // uncommitted windup. Do this only after the new target passed
        // every check. A remote or occupied target cannot cancel a hit.
        if reply.is_none() {
            for other in self.people.values_mut().filter(|r| r.target == Some(id)) {
                if let Some(m) = other.motion.take() {
                    debug_assert!(m.mobile);
                    other.memory = m.bout.street_memory();
                    other.next = tick + 15;
                }
            }
        }
        let recent = self.recent.get(&id).and_then(|last| {
            Some((
                last.fighter,
                u8::try_from(tick.saturating_sub(last.tick)).ok()?,
            ))
        });
        let r = self.people.entry(i).or_insert_with(|| Resident::new(w));
        self.serial = self.serial.wrapping_add(1).max(1);
        let p = pit.players.get_mut(&id).unwrap();
        if reply.is_none() {
            p.state.vx = 0.;
            p.state.vy = 0.;
            p.state.buf = 0;
            p.melee = melee::Melee::default();
        }
        p.approach.provoke();
        r.run = None;
        r.aside = None;
        r.owner = p.id.0;
        r.target = Some(id);
        r.velocity = [0.; 2];
        r.away = 0;
        let mut bout = game_sim::mobpit::sparring::Bout::street(
            (gap * 1000.).round() as i32,
            reply,
            r.memory,
            recent,
        );
        if let Some(run) = pass {
            bout.running_strike(run);
        }
        let mut motion = Motion::new(self.serial, tick, from, yaw, bout, keys);
        motion.opener = opener;
        if let Some((keys, aim)) = follow {
            motion.follow(tick, keys, aim);
        }
        r.motion = Some(motion);
        Ok(())
    }
}

impl MobPit {
    /// Public network state for local simulations, in stable route order.
    pub fn street_views(&self) -> Vec<FightView> {
        self.fights.people.iter().map(|(&i, r)| r.view(i)).collect()
    }

    pub(super) fn step_fights(&mut self, ctx: &mut Ctx<'_, Self>) {
        let mut fights = std::mem::take(&mut self.fights);
        for (id, (i, opening)) in std::mem::take(&mut fights.attempts) {
            if let Err(reason) = fights.begin(self, ctx, id, i, opening) {
                ctx.send(id, &PitEvent::FightRefused { reason });
            }
        }
        fights.yield_to_players(self);
        if !fights.people.is_empty() {
            fights.step(self, ctx);
        }
        self.fights = fights;
    }
}

impl Fights {
    fn step(&mut self, pit: &mut MobPit, ctx: &mut Ctx<'_, MobPit>) {
        let tick = ctx.tick();
        let cars: Vec<_> = pit
            .players
            .values()
            .filter_map(|p| Vehicle::of(p.state))
            .collect();
        let mut reserved = self.reserved(pit);
        for (&slot, r) in &mut self.people {
            let Some(id) = r.target else { continue };
            let Some(p) = pit
                .players
                .get(&id)
                .filter(|p| !p.leaving && p.dead_until.is_none())
            else {
                r.release();
                continue;
            };
            if let Some(mut m) = r.motion.take() {
                let free = m.mobile && p.state.drive == 0 && p.state.travel & living::USING == 0;
                if (available(p) || free) && m.step(r, pit, ctx, id, &cars, &reserved) {
                    // Later throws starting on this same tick must also
                    // account for the first player's newly chosen landing.
                    if !reserved.is_empty() && m.bout.exchange.is_some_and(|e| e.age == 0) {
                        m.reserve(id, &mut reserved);
                    }
                    r.motion = Some(m);
                    continue;
                }
                Self::finish(&mut self.recent, slot, r, id, m, tick);
            }
        }

        let floor = Footing::new(&pit.movement, ctx.colliders(), &cars);
        let space = self.make_room(pit);
        let mut replies = Vec::new();
        let mut occupied: Vec<_> = self
            .people
            .iter()
            .filter_map(|(&i, r)| r.motion.as_ref().map(|_| (i, r.at)))
            .collect();
        let planted: Vec<_> = self
            .people
            .values()
            .filter(|r| r.motion.is_some())
            .filter_map(|r| r.target)
            .collect();
        self.people.retain(|&i, r| {
            let (w, fallen) = self.routes[i];
            if r.motion.is_some() || fallen {
                return true;
            }
            if let Some(fall) = &mut r.knockdown {
                if fall.advance(r.hp == 0 && tick < r.next) {
                    return true;
                }
                r.knockdown = None;
                r.next = tick + 12;
                if r.hp == 0 {
                    r.hp = 100;
                }
            }
            if r.hp == 0 {
                if tick < r.next {
                    return true;
                }
                r.hp = 100;
            }
            if let Some(mut run) = r.run.take() {
                if run.advance(r, &floor) {
                    r.run = Some(run);
                } else {
                    r.next = tick + 12;
                }
                return true;
            }
            if let Some(id) = r.target {
                let p = &pit.players[&id];
                let at = position(p);
                let gap = distance(at, r.at);
                if gap > 10. || (at[2] - r.at[2]).abs() > 2. || p.state.drive != 0 {
                    r.away = r.away.saturating_add(1);
                    if r.away >= DISENGAGE {
                        r.release();
                    }
                } else {
                    r.away = 0;
                }
                if r.target.is_some() {
                    let yaw = (r.at[1] - at[1]).atan2(r.at[0] - at[0]);
                    r.face = wrap(yaw + std::f32::consts::PI);
                    let waiting = planted.contains(&id);
                    let mut azimuth = yaw;
                    let mut radius = if waiting { 2.05 } else { 0.975 };
                    // Keep a second pursuer on a free flank. They can close in
                    // again as soon as the current move finishes.
                    let mut goal = [
                        at[0] + azimuth.cos() * radius,
                        at[1] + azimuth.sin() * radius,
                    ];
                    for _ in 0..5 {
                        if !occupied
                            .iter()
                            .any(|&(_, q)| (q[0] - goal[0]).hypot(q[1] - goal[1]) < 0.88)
                        {
                            break;
                        }
                        azimuth += if i % 2 == 0 { 0.76 } else { -0.76 };
                        radius = radius.max(1.28);
                        goal = [
                            at[0] + azimuth.cos() * radius,
                            at[1] + azimuth.sin() * radius,
                        ];
                    }
                    r.walk(&floor, goal, if gap > 2.6 { 3.28 } else { 2.16 });
                    occupied.push((i, r.at));
                    if !waiting
                        && tick >= r.next
                        && distance(at, r.at) <= 1.045
                        && available(p)
                        && floor.connect(at, r.at, 0.22)
                    {
                        let reply = [
                            Action::Uppercut,
                            Action::Reach,
                            Action::Cross,
                            Action::Shoot,
                            Action::Hook,
                        ];
                        replies.push((id, i, reply[usize::from(r.memory.responses) % reply.len()]));
                    }
                    return true;
                }
            }

            if r.stand_clear(&floor, w, &space, tick) || r.wait_for_space(pit, &floor, w) {
                return true;
            }
            // A defeated or disengaged resident walks back to the same
            // point in the route. Release its clock only when feet coincide.
            r.walk(&floor, [w.x, w.y], 1.72);
            if r.velocity[0].hypot(r.velocity[1]) > 0.01 {
                r.face = r.velocity[1].atan2(r.velocity[0]);
            }
            (w.x - r.at[0]).hypot(w.y - r.at[1]) > 0.05
        });
        for (id, i, reply) in replies {
            if self.begin(pit, ctx, id, i, Opening::Reply(reply)).is_err() {
                self.people.get_mut(&i).unwrap().next = tick + 6;
            }
        }
    }
}
