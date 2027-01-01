//! One fighter can claim one living arena raider. The same simulation runs a
//! warm-up with a partner while the rune is idle. Only a real raider has an
//! entity to hurt, a kill to settle or a wave to advance.
use super::*;
use game_sim::mobpit::{
    fight::{Command, Playback},
    living,
    sparring::{
        Action, Bout, Mode, DOWN, EDGE, EVADE, GRAB, GUARD, HEAVY, LEFT, LIGHT, MODIFIER, RIGHT,
        WRESTLE,
    },
};
use game_sim::vesper::SHIELD;
use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI};

/// One row for both roles, so a snapshot cannot start a throw on only one
/// body. Most rooms never allocate a row. A zero rival denotes a trainer.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "fight", id = 12, global)]
pub struct FightView {
    pub owner: u32,
    pub rival: u32,
    pub round: u16,
    pub knockout: bool,
    pub approaching_grip: bool,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub playback: Vec<u8>,
}

const BUSY: u8 = 1;
const DISTANCE: u8 = 2;
const FOOTING: u8 = 3;
const OCCUPIED: u8 = 4;
const EQUIPMENT: u8 = 5;
const ATTACK: u16 = LIGHT | HEAVY | GRAB;

#[derive(Clone, Copy)]
struct Lane {
    origin: [f32; 3],
    yaw: f32,
}

impl Lane {
    fn at(self, metres: f32, across: f32) -> [f32; 2] {
        let [x, y, _] = self.origin;
        let (s, c) = self.yaw.sin_cos();
        [x + metres * c - across * s, y + metres * s + across * c]
    }

    fn clear(&self, pit: &MobPit, solids: &Colliders) -> bool {
        let ground = pit.movement.ground();
        let z = self.origin[2];
        // Sweep the whole strip including the exit of a throw. Sample both
        // feet across it. A small slope is fine, a curb, bank or hole isn't.
        for i in -8..=8 {
            let along = i as f32 * 0.38;
            let point = self.at(along, 0.);
            if point.into_iter().any(|n| n.abs() > movement::HALF - 1.1)
                || solids.overlaps(
                    point,
                    0.88,
                    [z + 0.12, z + 2.65],
                    !LAYER_FLOOR & !rooms::LAYER_HOLE,
                )
            {
                return false;
            }
            for across in [-0.54, 0., 0.54] {
                let at = self.at(along, across);
                if !rooms::floor_from(ground, at, z).is_some_and(|h| (h - z).abs() <= 0.105) {
                    return false;
                }
            }
        }
        true
    }

    fn near(self, point: [f32; 2], radius: f32) -> bool {
        let dx = point[0] - self.origin[0];
        let dy = point[1] - self.origin[1];
        let (s, c) = self.yaw.sin_cos();
        let along = (dx * c + dy * s).clamp(-2.9, 2.9);
        (dx - along * c).hypot(dy - along * s) < radius
    }
}

struct Fight {
    owner: u32,
    round: u16,
    mob: Option<usize>,
    lane: Lane,
    bout: Bout,
    playback: Playback,
    last_input: u64,
    pending: VecDeque<u16>,
    last_keys: u16,
    awaiting_view: bool,
    follow_up: Option<u16>,
    knockout: u16,
    closing: Option<(u16, u8)>,
    leave: bool,
}

impl Fight {
    fn front_grab(&self, keys: u16) -> bool {
        !self.bout.armed && keys & GRAB != 0 && keys & (DOWN | MODIFIER) == 0
    }

    fn approaching_grip(&self) -> bool {
        self.closing.is_some_and(|(keys, _)| self.front_grab(keys))
    }

    fn view(&self) -> FightView {
        let [x, y, z] = self.lane.origin;
        FightView {
            owner: self.owner,
            rival: self.mob.map_or(0, |i| i as u32 + 1),
            round: self.round,
            knockout: self.knockout > 0,
            approaching_grip: self.approaching_grip(),
            x,
            y,
            z,
            yaw: self.lane.yaw,
            playback: self.playback.encode(),
        }
    }

    fn receive(&mut self, tick: u64, keys: u16) {
        self.last_input = tick;
        self.awaiting_view = false;
        // A burst of funded commands still buys only one action tick per
        // room tick. Bound queued latency and preserve the newest release.
        if self.pending.back() == Some(&keys) {
            return;
        }
        if self.pending.len() == 5 {
            self.pending.pop_back();
        }
        self.pending.push_back(keys);
    }

    fn next(&mut self, tick: u64) -> u16 {
        // Distinguish a repeated physical press from a second tap even
        // while an approach or the entry to a grip suppresses its buttons.
        let sustained = LEFT | RIGHT | GUARD | if self.bout.armed { LIGHT } else { 0 };
        let keys = if let Some(keys) = self.pending.pop_front() {
            let previous = std::mem::replace(&mut self.last_keys, keys);
            keys & !(previous & ATTACK & !sustained)
        } else if tick.saturating_sub(self.last_input) <= 3 {
            self.last_keys & sustained
        } else {
            self.last_keys = 0;
            0
        };
        let me = self.bout.players[0];
        if self.leave {
            self.closing = None;
            self.follow_up = None;
            return 0;
        }
        if me.action == Action::Reach {
            // Release the opening grab for one tick so a queued second
            // press is still an edge, including a double tap for the whip.
            if me.age > 0 {
                return self.follow_up.take().unwrap_or(keys);
            }
            if keys & ATTACK != 0 {
                self.follow_up.get_or_insert(keys);
            }
            return keys & !ATTACK;
        }
        // Back cancels an approaching strike. During a front grab the
        // stick selects the next throw instead. Keep the grip even if
        // the player tilts the stick before pressing the button.
        let forward = if self.bout.facing(0) > 0 { RIGHT } else { LEFT };
        let retreat = (LEFT | RIGHT) ^ forward;
        if self.bout.exchange.is_some()
            || me.action != Action::Ready
            || keys & (EVADE | GUARD) != 0
            || (keys & retreat != 0 && !self.approaching_grip() && !self.front_grab(keys))
        {
            self.closing = None;
            self.follow_up = None;
            return keys;
        }
        if keys & ATTACK != 0 {
            if self.approaching_grip() {
                self.follow_up.get_or_insert(keys);
            } else if self.closing.is_none() {
                self.closing = Some((keys, if keys & GRAB != 0 { 50 } else { 36 }));
            }
        }
        let Some((press, left)) = self.closing.take() else {
            return keys;
        };
        let reach = if self.bout.armed {
            if press & GRAB != 0 {
                1100
            } else {
                1440
            }
        } else if press & (DOWN | MODIFIER) != 0 && press & (HEAVY | GRAB) != 0 {
            1240
        } else if press & GRAB != 0 {
            1160
        } else {
            1020
        };
        if left > 0 && self.bout.gap() > reach {
            self.closing = Some((press, left - 1));
            return forward;
        }
        press
    }

    /// A clean exit waits for neutral. If the terrain or connection
    /// interrupts an earlier phase, do not reset a living attacker's clock.
    fn release(&self, mobs: &mut [Mob]) {
        let Some(m) = self.mob.and_then(|i| mobs.get_mut(i)) else {
            return;
        };
        if m.state != MobState::Chase || m.away.is_some() {
            return;
        }
        let attacker = self.bout.players[1];
        if let Some(left) = attacker
            .action
            .contact()
            .filter(|_| !attacker.resolved())
            .and_then(|hit| hit.checked_sub(attacker.age))
        {
            m.state = MobState::Windup;
            m.timer = left.saturating_add(1);
        } else if !matches!(attacker.action, Action::Ready | Action::Cover) {
            m.state = MobState::Recover;
            m.timer = attacker
                .action
                .duration()
                .saturating_sub(attacker.age)
                .clamp(1, RECOVER_TICKS);
        }
    }

    fn place(&self, pit: &mut MobPit, id: PlayerId) {
        let b = &self.bout;
        let p = pit.players.get_mut(&id).unwrap();
        let roots = b.room_positions();
        let at = |i: usize| self.lane.at(roots[i] as f32 / 1000., 0.);
        [p.state.x, p.state.y] = at(0);
        p.state.z = floor_from(pit.movement.ground(), at(0), self.lane.origin[2]);
        p.face = if b.facing(0) == 1 {
            self.lane.yaw
        } else {
            self.lane.yaw + PI
        };
        p.face = p.face.sin().atan2(p.face.cos());
        if let Some(i) = self.mob.filter(|_| self.knockout == 0) {
            let m = &mut pit.mobs[i];
            [m.x, m.y] = at(1);
            m.face = (-p.face.sin()).atan2(-p.face.cos());
        }
    }

    fn step(&mut self, pit: &mut MobPit, ctx: &mut Ctx<'_, MobPit>, id: PlayerId) -> bool {
        let Some(p) = pit.players.get(&id) else {
            return false;
        };
        if !available(p) || ctx.tick().saturating_sub(self.last_input) > 45 {
            return false;
        }
        if self.knockout > 0 {
            // Damage and the kill fact have already settled. Let the fall
            // finish even when the owner asks to leave during hit-stop.
            self.playback.record(&mut self.bout, 0);
            // Follow the winner through the dismount. Leaving their room
            // hitbox at impact would snap them back on the next focus.
            if self.lane.clear(pit, ctx.colliders()) {
                self.place(pit, id);
            }
            self.knockout -= 1;
            return self.knockout > 0;
        }
        if let Some(i) = self.mob {
            let m = &pit.mobs[i];
            if m.state == MobState::Dead
                || !pit.encounter.hunting()
                || m.away.is_some()
                || m.support.travel != living::FOOT
                || self.bout.armed && !armed_kit(p)
            {
                return false;
            }
        } else if !pit.encounter.practice_open() || self.leave {
            return false;
        }
        if self.leave
            && self.bout.exchange.is_none()
            && self
                .bout
                .players
                .iter()
                .all(|p| matches!(p.action, Action::Ready | Action::Cover))
        {
            return false;
        }
        // A change to the terrain invalidates the lane. Neither actor may
        // keep walking on the old height above a fresh excavation.
        if !self.lane.clear(pit, ctx.colliders()) {
            return false;
        }
        // A command carrying the new round ID proves the client has
        // received the pair. Never spend a counter drill's opening wind-up
        // while the first two avatars and their shaders are still loading.
        if self.awaiting_view {
            return true;
        }
        let keys = self.next(ctx.tick());
        let serial = self.bout.feedback.serial;
        // Keep the opening guard still until the first move, except for
        // counter drills where the partner takes the initiative.
        let waiting = matches!(self.bout.mode, Mode::Practice | Mode::Spar)
            && self.bout.tick == 0
            && keys & !WRESTLE == 0;
        if !waiting {
            self.playback.record(&mut self.bout, keys);
        }
        self.place(pit, id);
        let b = &self.bout;
        let p = pit.players.get_mut(&id).unwrap();
        let Some(i) = self.mob else { return true };
        p.melee.paired_defense(&b.players[0]);
        p.approach.provoke();
        let m = &mut pit.mobs[i];
        let hit = b.feedback;
        if serial != hit.serial && hit.points != 0 {
            let amount = i32::from(hit.points);
            if hit.who == 0 {
                let damage = if b.armed {
                    p.wardrobe.kit().strike(amount)
                } else {
                    amount
                };
                pit.hurt_mob(ctx, Killer::Here(id), i, damage);
                if pit.mobs[i].state == MobState::Dead {
                    self.playback.knockout = Some(b.tick);
                    self.knockout = b.knockout_ticks();
                    return true;
                }
            } else {
                let sector = game_sim::vesper::condition::Body::sector(
                    p.face,
                    [m.x - p.state.x, m.y - p.state.y],
                );
                let scaled = scale_damage(amount, pit.world.hood_tier);
                let damage = p.wardrobe.kit().received(
                    scaled,
                    hit.kind == game_sim::mobpit::sparring::ResultKind::Blocked,
                );
                pit.hurt_player(ctx, id, damage, sector);
            }
        }
        pit.mobs[i].state != MobState::Dead && pit.players[&id].dead_until.is_none()
    }
}

fn armed_kit(p: &Player) -> bool {
    let kit = p.wardrobe.kit();
    kit.has(SWORD) && kit.has(SHIELD)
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

#[derive(Default)]
pub(super) struct Fights {
    serial: u16,
    active: BTreeMap<PlayerId, Fight>,
    starts: BTreeMap<PlayerId, Command>,
}

impl Fights {
    pub fn engaged(&self, id: PlayerId) -> bool {
        self.active.contains_key(&id)
    }
    pub fn claimed(&self, i: usize) -> bool {
        self.active.values().any(|f| f.mob == Some(i))
    }
    /// A free raider may press a fighter from the flank. The rest give
    /// the pair room. Never launch a new windup into a locked throw or a
    /// get-up, and never erase an attack that was already telegraphed.
    pub fn flankers(&self, mobs: &[Mob]) -> BTreeMap<PlayerId, Option<usize>> {
        self.active
            .iter()
            .filter(|(_, f)| f.mob.is_some())
            .map(|(&id, f)| {
                let me = f.bout.players[0];
                if f.knockout > 0 || f.bout.exchange.is_some() || me.action == Action::Rise {
                    return (id, None);
                }
                let [x, y] = f.lane.at(me.x as f32 / 1000., 0.);
                let next = mobs
                    .iter()
                    .enumerate()
                    .filter(|(i, m)| {
                        m.target == Some(id)
                            && m.away.is_none()
                            && matches!(
                                m.state,
                                MobState::Chase | MobState::Windup | MobState::Recover
                            )
                            && !self.claimed(*i)
                    })
                    .min_by(|(_, a), (_, b)| {
                        // The attacking raider owns the slot through its
                        // recovery. Otherwise prefer the nearest chaser.
                        let compare = |m: &Mob| dist((x, y), (m.x, m.y));
                        (a.state == MobState::Chase)
                            .cmp(&(b.state == MobState::Chase))
                            .then_with(|| compare(a).total_cmp(&compare(b)))
                    })
                    .map(|(i, _)| i);
                (id, next)
            })
            .collect()
    }

    /// Unclaimed mobs can still circle and strike at normal reach. Keep
    /// their feet out of an occupied throw, even across a change of sides.
    pub fn separate(&self, i: usize, mob: &mut Mob) -> bool {
        if self.active.is_empty()
            || self.claimed(i)
            || mob.state == MobState::Dead
            || mob.away.is_some()
        {
            return false;
        }
        let mut moved = false;
        let min = PLAYER_RADIUS + tier_stats(mob.tier).3 + 0.20;
        for f in self.active.values() {
            if f.knockout > 0 || (mob.support.z - f.lane.origin[2]).abs() > 0.6 {
                continue;
            }
            let [lo, hi] = f.bout.occupied().map(|v| v as f32 / 1000.);
            let (s, c) = f.lane.yaw.sin_cos();
            let projection = (mob.x - f.lane.origin[0]) * c + (mob.y - f.lane.origin[1]) * s;
            let [x, y] = f.lane.at(projection.clamp(lo, hi), 0.);
            let (dx, dy) = (mob.x - x, mob.y - y);
            let distance = dx.hypot(dy);
            if distance < min {
                let push = (min - distance).min(0.24);
                let (nx, ny) = if distance > 0.001 {
                    (dx / distance, dy / distance)
                } else {
                    (-s, c)
                };
                mob.x += nx * push;
                mob.y += ny * push;
                moved = true;
            }
        }
        moved
    }

    pub fn remove(&mut self, id: PlayerId, mobs: &mut [Mob]) {
        if let Some(f) = self.active.remove(&id) {
            f.release(mobs);
        }
        self.starts.remove(&id);
    }
    pub fn after_wave_change(&mut self, run: &encounter::Encounter) {
        self.active.retain(|_, f| {
            if f.mob.is_some() {
                run.hunting() || f.knockout > 0
            } else {
                run.practice_open()
            }
        });
    }
    pub fn replicate(&self, out: &mut WorldView) {
        for f in self.active.values() {
            out.add(0x30000 + f.owner, &f.view());
        }
    }
    pub fn request(&mut self, id: PlayerId, cmd: Command, tick: u64) {
        if let Some(fight) = self.active.get_mut(&id) {
            match cmd {
                Command::Play { round, keys } if round == fight.round => fight.receive(tick, keys),
                Command::Leave { round } if round == fight.round => {
                    fight.leave = true;
                    fight.last_input = tick;
                }
                Command::Start { target: 0, .. } if fight.mob.is_none() => {
                    self.starts.entry(id).or_insert(cmd);
                }
                _ => {}
            }
        } else if matches!(cmd, Command::Start { .. }) {
            self.starts.entry(id).or_insert(cmd);
        }
    }

    fn free(&self, lane: Lane, player: PlayerId) -> bool {
        self.active.iter().all(|(&id, f)| {
            id == player || (-3..=3).all(|i| !f.lane.near(lane.at(i as f32, 0.), 1.95))
        })
    }

    fn start(
        &mut self,
        pit: &mut MobPit,
        ctx: &Ctx<'_, MobPit>,
        id: PlayerId,
        command: Command,
    ) -> Result<(), u8> {
        let Command::Start {
            target,
            mode,
            armed,
            keys,
        } = command
        else {
            return Err(BUSY);
        };
        let p = pit.players.get(&id).ok_or(BUSY)?;
        if !available(p) || p.swing_cd > 0 || p.shot_anim > 0 || p.hands.visible() != 0 {
            return Err(BUSY);
        }
        let [x, y, z] = [p.state.x, p.state.y, p.state.z];
        let mut bout = if armed {
            Bout::armed(mode)
        } else {
            Bout::new(mode)
        };
        let (lane, mob) = if let Some(i) = target.checked_sub(1).map(usize::from) {
            if !pit.encounter.hunting() {
                return Err(BUSY);
            }
            if self.claimed(i) {
                return Err(OCCUPIED);
            }
            if armed && !armed_kit(p) {
                return Err(EQUIPMENT);
            }
            let m = pit.mobs.get(i).ok_or(DISTANCE)?;
            if m.state == MobState::Windup && m.target != Some(id) {
                return Err(OCCUPIED);
            }
            let dx = m.x - x;
            let dy = m.y - y;
            let gap = dx.hypot(dy);
            if m.guest
                || m.away.is_some()
                || m.state == MobState::Dead
                || m.support.travel != living::FOOT
                || (m.support.z - z).abs() > 0.16
                || !(0.2..=5.).contains(&gap)
                || pit.movement.screened_by_earth([x, y, z + 1.], m.centre())
            {
                return Err(DISTANCE);
            }
            // Slide the available strip along the line of approach if
            // scenery blocks one end. Both people keep their world position
            // and there is still a complete, clear path for every throw.
            let half = (gap * 500.).round().max(if armed { 550. } else { 443. }) as i32;
            let yaw = dy.atan2(dx);
            let (s, c) = yaw.sin_cos();
            let mut refusal = FOOTING;
            let (lane, shift) = [
                0, 420, -420, 840, -840, 1260, -1260, 1680, -1680, 2100, -2100,
            ]
            .into_iter()
            .filter(|shift: &i32| half + shift.abs() <= EDGE)
            .find_map(|shift| {
                let delta = shift as f32 / 1000.;
                let lane = Lane {
                    origin: [x + dx * 0.5 + delta * c, y + dy * 0.5 + delta * s, z],
                    yaw,
                };
                if !lane.clear(pit, ctx.colliders()) {
                    None
                } else if !self.free(lane, id) {
                    refusal = OCCUPIED;
                    None
                } else {
                    Some((lane, shift))
                }
            })
            .ok_or(refusal)?;
            bout.players[0].x = -half - shift;
            bout.players[1].x = half - shift;
            // A pending raider attack survives focus. Entering and leaving
            // focus repeatedly must never parry a blow for free.
            if m.state == MobState::Windup {
                let attack = if armed {
                    Action::Cleave
                } else {
                    Action::Uppercut
                };
                let first = attack.contact().unwrap();
                bout.players[1].action = attack;
                bout.players[1].age = first.saturating_sub(m.timer.max(1));
            } else {
                bout.delay_partner(if m.state == MobState::Recover {
                    m.timer
                } else {
                    10
                });
            }
            (lane, Some(i))
        } else {
            if !pit.encounter.practice_open() {
                return Err(BUSY);
            }
            bout.delay_partner(if mode == Mode::Counter { 60 } else { 40 });
            // Start at the player's feet. Search orientations, never warp
            // the player across a wall to make a move fit.
            let offset = -bout.players[0].x as f32 / 1000.;
            let prior = self.active.get(&id).map(|f| f.lane);
            let lane = prior
                .into_iter()
                .chain((0..16).map(|k| {
                    let yaw = (k % 4) as f32 * FRAC_PI_2 + (k / 4) as f32 * PI / 8.;
                    Lane {
                        origin: [x + offset * yaw.cos(), y + offset * yaw.sin(), z],
                        yaw,
                    }
                }))
                .find(|&lane| self.free(lane, id) && lane.clear(pit, ctx.colliders()))
                .ok_or(FOOTING)?;
            (lane, None)
        };
        self.serial = self.serial.wrapping_add(1).max(1);
        let p = pit.players.get_mut(&id).unwrap();
        p.state.vx = 0.;
        p.state.vy = 0.;
        p.state.buf = 0;
        p.melee = melee::Melee::default();
        if let Some(i) = mob {
            p.approach.provoke();
            pit.mobs[i].state = MobState::Chase;
            pit.mobs[i].target = Some(id);
            pit.mobs[i].timer = 0;
        }
        self.active.insert(
            id,
            Fight {
                owner: p.id.0,
                round: self.serial,
                mob,
                lane,
                playback: Playback::new(&bout),
                bout,
                last_input: ctx.tick(),
                pending: VecDeque::from([keys]),
                last_keys: 0,
                awaiting_view: mode == Mode::Counter && keys & !WRESTLE == 0,
                follow_up: None,
                knockout: 0,
                closing: None,
                leave: false,
            },
        );
        Ok(())
    }
}

impl MobPit {
    /// The exact row a player or room spectator receives.
    pub fn fight_view(&self, id: PlayerId) -> Option<FightView> {
        self.fights.active.get(&id).map(Fight::view)
    }
    pub(super) fn step_fights(&mut self, ctx: &mut Ctx<'_, Self>) {
        let mut fights = std::mem::take(&mut self.fights);
        for (id, cmd) in std::mem::take(&mut fights.starts) {
            if let Err(reason) = fights.start(self, ctx, id, cmd) {
                ctx.send(id, &PitEvent::FightRefused { reason });
            }
        }
        fights.active.retain(|&id, f| {
            let keep = f.step(self, ctx, id);
            if !keep {
                f.release(&mut self.mobs);
                if let Some(p) = self.players.get_mut(&id) {
                    p.melee = melee::Melee::default();
                }
            }
            keep
        });
        self.fights = fights;
    }
}
