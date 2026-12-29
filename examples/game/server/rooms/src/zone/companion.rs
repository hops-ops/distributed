//! A companion assists its owner for the five seconds after an accepted attack.
//! Only the room chooses a victim. A launch locks the specific life of a
//! mob and checks it again at contact, before ordinary damage settlement.
use super::*;

mod trail;
use mobpit_crawler::companions as coats;
use rooms::companion::*;
use trail::{Field, Trail};

const PROTECTION: u8 = 120;
const SPECIAL: u16 = 30 * 12;
const TRAIT_LEVEL: u32 = 2;
const CONTACT: u8 = 15;
const MANUAL_PRIORITY: u16 = 6;
const BONUS_LIMIT: u32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, GameRecord)]
pub struct CompanionSkill {
    /// Damage of the first automatic attack.
    pub attack: u8,
    /// Ticks between assists.
    pub recovery: u8,
    /// Damage or healing at level one. Guard uses the separate duration.
    pub power: u8,
}

fn skill(kind: u8) -> CompanionSkill {
    let (attack, recovery, power) = match kind {
        HAWK => (6, 60, 22),
        OWL => (4, 75, 18),
        DOG => (6, 60, 0),
        CAT => (5, 48, 26),
        GOAT => (7, 75, 18),
        _ => (0, 0, 0),
    };
    CompanionSkill {
        attack,
        recovery,
        power,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, GameRecord)]
pub struct CompanionRules {
    /// Index zero describes the hawk (species one).
    pub skills: Vec<CompanionSkill>,
    pub ranks: Vec<BondRank>,
    pub guard_seconds: u8,
    pub cooldown_seconds: u8,
    pub bonus_limit: u32,
    pub trait_level: u32,
}

pub(super) fn rules() -> CompanionRules {
    CompanionRules {
        skills: (HAWK..=GOAT).map(skill).collect(),
        ranks: training::ranks().to_vec(),
        guard_seconds: PROTECTION / 30,
        cooldown_seconds: (SPECIAL / 30) as u8,
        bonus_limit: BONUS_LIMIT,
        trait_level: TRAIT_LEVEL,
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, GameRecord)]
pub(super) struct Bond {
    pub roster: u8,
    pub cooldown: u16,
    recovery: u8,
    stamp: u64,
    guard: u8,
}

impl Bond {
    pub fn visible(self) -> u8 {
        coats::visible(self.roster)
    }

    pub(super) fn kind(self) -> u8 {
        coats::kind(self.roster)
    }

    pub fn validated(mut self) -> Self {
        if !coats::valid(self.roster) {
            self.roster = 0;
        }
        self.cooldown = self.cooldown.min(SPECIAL);
        self.recovery = self.recovery.min(75);
        self.guard = if self.kind() == DOG {
            self.guard
                .min(PROTECTION + 60)
                .min(self.cooldown.min(255) as u8)
        } else {
            0
        };
        self
    }
}

// The owner carries recovery and protection between rooms. A target and a
// local trail never travel. Read the earlier bird-only ticket as well.
#[derive(GameRecord)]
struct BirdHandoff {
    actor: VehicleHandoff,
    kind: u8,
    cooldown: u16,
    recovery: u8,
    stamp: u64,
}

impl Handoff {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        use distributed_game::codec::from_bytes;
        from_bytes::<Self>(bytes).ok().or_else(|| {
            let old = from_bytes::<BirdHandoff>(bytes).ok()?;
            Some(Self {
                actor: old.actor,
                bond: Bond {
                    roster: old.kind,
                    cooldown: old.cooldown,
                    recovery: old.recovery,
                    stamp: old.stamp,
                    guard: 0,
                },
            })
        })
    }
}

#[derive(GameRecord)]
pub(super) struct Handoff {
    pub actor: VehicleHandoff,
    pub bond: Bond,
}

// Guest slots can be reused within a flight. Their local generation
// stays at zero, so identify the particular loan from a neighbour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Life {
    Local(u32),
    Visitor(u8, u64),
}

impl Life {
    fn of(m: &Mob) -> Self {
        m.visit.as_ref().map_or(Self::Local(m.generation), |v| {
            Self::Visitor(v.side, v.held.transfer())
        })
    }
}

#[derive(Default)]
pub(super) struct Companion {
    pub bond: Bond,
    pub training: training::Trainer,
    /// Damage or healing at launch, even if an equipment receipt arrives mid-flight.
    bonus: u8,
    action: u8,
    ticks: u8,
    point: [i8; 3],
    requested: bool,
    greeting: u8,
    greeting_blocked: u8,
    no_target: u8,
    dirty: bool,
    target: Option<(usize, Life)>,
    trail: Option<Trail>,
}

// Use the same centimetres, heading and pace as the last public pose.
// A receiving room owns its ground and never accepts a target or path.
#[derive(GameRecord)]
pub(super) struct Formation {
    motion: u16,
    offset: u32,
}

impl Formation {
    fn pose(self) -> GroundPose {
        GroundPose::unpack(u32::from(self.motion) << 16, self.offset)
    }
}

impl Companion {
    pub(super) fn formation(&self, owner: MoveState) -> Option<Formation> {
        let (status, offset) = self.trail.as_ref()?.pose(owner, 0).pack(0, 0);
        Some(Formation {
            motion: (status >> 16) as u16,
            offset,
        })
    }

    pub fn load(&mut self, roster: u8, stamp: u64, ready_ms: u64, now: u64) {
        if stamp > self.bond.stamp && !self.dirty && coats::valid(roster) {
            if coats::kind(roster) != self.bond.kind() {
                self.switch(coats::kind(roster));
            }
            self.bond.roster = roster;
            self.bond.stamp = stamp;
        }
        let left = ready_ms
            .saturating_sub(now)
            .min(u64::from(SPECIAL) * 1000 / 30);
        self.bond.cooldown = self.bond.cooldown.max((left * 30).div_ceil(1000) as u16);
    }

    fn save(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let now = ctx.unix_ms();
        self.bond.stamp = now.max(self.bond.stamp.saturating_add(1));
        let change = mobpit_crawler::SaveCompanionInput {
            kind: self.bond.roster,
            stamp: self.bond.stamp,
            ready_ms: if self.bond.cooldown == 0 {
                0
            } else {
                now.saturating_add(u64::from(self.bond.cooldown) * 1000 / 30)
            },
        };
        if let Ok(fact) = ctx.fact(&change) {
            let _ = ctx.queue_fact_for(id, fact);
        }
    }

    pub fn pose(&self, owner: MoveState) -> (u32, u32) {
        let clock = if self.greeting != 0 {
            self.greeting.div_ceil(GREETING_STEP)
        } else if self.action == 0 && self.greeting_blocked != 0 {
            GREETING_BLOCKED
        } else {
            (self.action << 5) | self.ticks
        };
        let cooldown = self.bond.cooldown.div_ceil(30) as u8;
        let (status, offset) = if let Some(trail) = &self.trail {
            trail
                .pose(owner, self.bond.guard.div_ceil(30))
                .pack(clock, cooldown)
        } else {
            let [x, y, z] = self.point;
            (
                u32::from_le_bytes([clock, cooldown, 0, 0]),
                u32::from_le_bytes([x as u8, y as u8, z as u8, 0]),
            )
        };
        (
            status | if self.no_target > 0 { NO_TARGET } else { 0 },
            offset,
        )
    }

    fn switch(&mut self, kind: u8) {
        self.land();
        self.trail = None;
        self.bond.roster = coats::select(self.bond.roster, kind);
        self.bond.guard = 0;
        self.requested = false;
    }

    pub fn command(&mut self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId, order: u16) {
        if order >> 8 == 2 {
            // The benefit of a cast and its cooldown are one choice.
            if self.bond.cooldown == 0 && !self.requested {
                self.training.choose(ctx, id, self.bond.kind(), order as u8);
            }
        } else {
            self.order(order);
        }
    }

    fn order(&mut self, order: u16) {
        if let Some(kind) = selection(order) {
            if kind != self.bond.kind() {
                self.switch(kind);
                self.dirty = true;
            }
        } else if order == 3 && self.bond.kind() != 0 {
            self.requested = true;
        } else if order >> 8 == 3
            && order as u8 == self.bond.kind()
            && self.bond.kind() != 0
            && self.action == 0
            && self.greeting == 0
            && !self.requested
        {
            self.greeting = GREETING * GREETING_STEP;
            self.greeting_blocked = 0;
        } else if order >> 8 == 1 {
            // An absolute, species-specific coat order never calls a pet or
            // resets its guard, movement, attack, cooldown or target.
            if let Some(next) = coats::recolor(self.bond.roster, order as u8) {
                self.bond.roster = next;
                self.dirty = true;
            }
        }
    }

    pub fn guarded_damage(&self, damage: i32) -> i32 {
        if self.bond.kind() == DOG && self.bond.guard > 0 {
            (damage + 1) / 2
        } else {
            damage
        }
    }

    fn land(&mut self) {
        self.greeting = 0;
        self.greeting_blocked = 0;
        self.target = None;
        self.no_target = 0;
        self.ticks = 0;
        self.action = 0;
        self.point = [0; 3];
    }
}

fn reachable(s: MoveState, m: &Mob, ground: &Colliders) -> Option<([i8; 3], f32)> {
    if m.state == MobState::Dead || m.away.is_some() || !m.within_melee_height(s.z) {
        return None;
    }
    let z = m.support.z + mob_height(m.tier) * 0.68 - s.z;
    let (x, y) = (m.x - s.x, m.y - s.y);
    let distance = x.hypot(y);
    if distance > 8. {
        return None;
    }
    let length = distance.hypot(z - 1.45);
    if length > 0.01 {
        let ray = Ray::new([s.x, s.y, s.z + 1.45], [x, y, z - 1.45], length).mask(LASER_MASK);
        if ground.raycast(&ray).is_some() {
            return None;
        }
    }
    Some(([x, y, z].map(|v| (v * 10.).round() as i8), distance))
}

struct Hit {
    index: usize,
    action: u8,
    damage: i32,
}

fn step(p: &mut Player, mobs: &[Mob], field: &Field<'_>, elapsed: u16) -> Option<Hit> {
    let pet = &mut p.pet;
    let request = std::mem::take(&mut pet.requested);
    let ticks = elapsed.min(255) as u8;
    let kind = pet.bond.kind();
    pet.bond.cooldown = pet.bond.cooldown.saturating_sub(elapsed);
    pet.bond.recovery = pet.bond.recovery.saturating_sub(ticks);
    pet.bond.guard = pet.bond.guard.saturating_sub(ticks);
    pet.no_target = pet.no_target.saturating_sub(ticks);
    if kind == 0 || p.dead_until.is_some() || p.leaving || p.state.drive != 0 {
        pet.land();
        pet.bond.guard = 0;
        pet.trail = None;
        return None;
    }
    // There is no action queue or cooldown for a greeting. Preserve
    // the first tick of every manual order and automatic assist.
    let asking = pet.greeting == GREETING * GREETING_STEP;
    pet.greeting_blocked = pet.greeting_blocked.saturating_sub(ticks);
    if pet.greeting != 0 {
        let quiet = !request
            && p.approach.alert == 0
            && p.state.travel & (rooms::living::MODE | rooms::living::USING) == rooms::living::FOOT
            && p.state.air == 0
            && p.state.dash == 0
            && p.state.vx.hypot(p.state.vy) < 0.12
            && p.swing_anim == 0
            && p.shot_anim == 0
            && p.melee.defense() == 0
            && p.hands.visible() == 0
            && p.pull.is_none();
        pet.greeting = if quiet {
            pet.greeting.saturating_sub(ticks)
        } else {
            0
        };
    }
    if kind >= DOG {
        let trail = pet
            .trail
            .get_or_insert_with(|| Trail::start(field, p.state, p.face, kind));
        if !trail.remember(field, p.state, p.face, kind) {
            pet.land();
        } else if pet.target.is_none() || pet.ticks <= CONTACT - 3 {
            if pet.greeting != 0 && trail.greet(field, p.state, p.face, kind, elapsed) {
                return None;
            }
            pet.greeting = 0;
            trail.follow(field, p.state, p.face, elapsed);
        }
    }
    // Only signal a refused invitation. Moving on from an accepted
    // gesture is normal. Never hide an ability with this idle stamp.
    if asking && pet.greeting == 0 && !request {
        pet.greeting_blocked = 30;
    }
    let bonus = p.level.saturating_sub(1).min(BONUS_LIMIT) as i32;
    let special = request && pet.bond.cooldown == 0;
    // The ability button can still show ready when an automatic strike
    // starts in the room. For the first 200 ms, a valid cast replaces it.
    // Count skipped ticks too. Never queue a late cast or refund a hit.
    if special
        && pet.action == STRIKE
        && u16::from(FLIGHT - pet.ticks).saturating_add(elapsed) <= MANUAL_PRIORITY
        && (kind != OWL || p.hp < PLAYER_HP)
    {
        pet.land();
    }
    if pet.ticks > 0 {
        let before = pet.ticks;
        pet.ticks = before.saturating_sub(ticks);
        let mut hit = None;
        if before > CONTACT {
            if pet.action == MEND && pet.ticks <= CONTACT {
                p.hp = (p.hp + i32::from(skill(kind).power) + 2 * bonus + i32::from(pet.bonus))
                    .min(PLAYER_HP);
            } else if let Some((index, life)) = pet.target {
                let target = mobs
                    .get(index)
                    .filter(|m| Life::of(m) == life)
                    .and_then(|m| reachable(p.state, m, field.solids).map(|(point, _)| (m, point)));
                let Some((m, point)) = target else {
                    pet.land();
                    return None;
                };
                if let Some(trail) = &mut pet.trail {
                    if !trail.can_reach(field, m)
                        || (!trail.rush(field, m, before, elapsed) && pet.ticks <= CONTACT)
                    {
                        pet.land();
                        return None;
                    }
                } else {
                    pet.point = point;
                }
                if pet.ticks <= CONTACT {
                    let damage = if pet.action == STRIKE {
                        i32::from(skill(kind).attack) + bonus
                    } else {
                        i32::from(skill(kind).power) + 2 * bonus
                    };
                    hit = Some(Hit {
                        index,
                        action: pet.action,
                        damage: damage + i32::from(pet.bonus),
                    });
                }
            }
        }
        if pet.ticks == 0 {
            pet.land();
        }
        return hit;
    }
    if special && kind == OWL {
        if p.hp >= PLAYER_HP {
            return None;
        }
        pet.action = MEND;
    } else if special && kind == DOG {
        pet.action = GUARD;
    } else {
        if !special && (pet.bond.recovery != 0 || p.approach.alert == 0) {
            return None;
        }
        let nearest = mobs
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let hit = reachable(p.state, m, field.solids)?;
                if let Some(trail) = &pet.trail {
                    if (!special && hit.1 > 4.5) || !trail.can_reach(field, m) {
                        return None;
                    }
                }
                Some((i, hit))
            })
            .min_by(|(_, a), (_, b)| a.1.total_cmp(&b.1));
        let Some((i, (point, _))) = nearest else {
            // No client-side timeout can distinguish a slow reply from a
            // miss. Only an explicit attempt can produce this cue.
            if special {
                pet.no_target = 36;
            }
            return None;
        };
        pet.point = point;
        pet.target = Some((i, Life::of(&mobs[i])));
        pet.action = match (special, kind) {
            (false, _) => STRIKE,
            (_, CAT) => POUNCE,
            (_, GOAT) => CHARGE,
            _ => STOOP,
        };
        if special {
            p.approach.provoke();
        }
    }
    let rank = pet.training.benefit(kind, special);
    if special {
        if pet.action == GUARD {
            pet.bond.guard = PROTECTION + rank.star_guard * 30;
        }
        pet.bond.cooldown = SPECIAL - u16::from(rank.star_haste) * 30;
        pet.dirty = true;
    }
    pet.bonus = if special {
        rank.star_power
    } else {
        rank.fang_damage
    };
    pet.no_target = 0;
    pet.bond.recovery = skill(kind).recovery - if special { 0 } else { rank.fang_haste };
    pet.ticks = FLIGHT;
    None
}

// Flint's level-two charge sends a shock through nearby enemies on the
// same floor. A wall or a room boundary stops it.
fn shock(origin: &Mob, other: &Mob, solids: &Colliders) -> bool {
    if other.state == MobState::Dead || other.away.is_some() {
        return false;
    }
    let diff = [
        other.x - origin.x,
        other.y - origin.y,
        other.support.z - origin.support.z,
    ];
    let len = diff[0].hypot(diff[1]).hypot(diff[2]);
    let base = [origin.x, origin.y, origin.support.z + 0.48];
    len <= 2.0
        && diff[2].abs() <= 0.65
        && (len < 0.01
            || solids
                .raycast(&Ray::new(base, diff, len).mask(LASER_MASK))
                .is_none())
}

impl MobPit {
    /// Place the follower before the first view, including for an old
    /// ticket that carries only the species and the combat clocks.
    pub(super) fn place_companion(
        &mut self,
        id: PlayerId,
        solids: &Colliders,
        formation: Option<Formation>,
    ) {
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        let kind = p.pet.bond.kind();
        if kind < DOG || p.state.drive != 0 || p.dead_until.is_some() {
            return;
        }
        let field = Field {
            movement: &self.movement,
            landscape: &self.landscape,
            solids,
        };
        p.pet.trail = Some(Trail::arrive(
            &field,
            p.state,
            p.face,
            kind,
            formation.map(Formation::pose),
        ));
    }

    pub(super) fn refresh_companion_supports(&mut self, solids: &Colliders) {
        let field = Field {
            movement: &self.movement,
            landscape: &self.landscape,
            solids,
        };
        for player in self.players.values_mut() {
            if let Some(trail) = &mut player.pet.trail {
                trail.ground_changed(&field);
            }
        }
    }

    pub(super) fn step_companions(&mut self, ctx: &mut Ctx<'_, Self>) {
        let elapsed = u16::try_from(ctx.dropped_ticks().saturating_add(1)).unwrap_or(u16::MAX);
        let mut hits = Vec::new();
        for (&id, p) in &mut self.players {
            let field = Field {
                movement: &self.movement,
                landscape: &self.landscape,
                solids: ctx.colliders(),
            };
            if let Some(hit) = step(p, &self.mobs, &field, elapsed) {
                hits.push((id, hit, p.pet.bond.kind(), p.level));
            }
            p.pet.save(ctx, id);
        }
        for (
            id,
            Hit {
                index: i,
                action,
                mut damage,
            },
            kind,
            level,
        ) in hits
        {
            let mob = &mut self.mobs[i];
            if mob.state == MobState::Dead || mob.away.is_some() {
                continue;
            }
            // Resolve against the state at contact, before this tick's slam.
            if action == CHARGE && mob.tier != BOSS_TIER {
                mob.state = MobState::Recover;
                mob.timer = 30;
                mob.target = Some(id);
            }
            if level >= TRAIT_LEVEL {
                let max = pack_hp(mob.tier, mob.difficulty, &self.pack);
                match kind {
                    HAWK if mob.hp <= max / 3 => damage += 5,
                    OWL if mob.tier != BOSS_TIER && mob.state == MobState::Windup => {
                        mob.state = MobState::Recover;
                        mob.timer = RECOVER_TICKS;
                    }
                    DOG => {
                        if let Some(p) = self.players.get_mut(&id) {
                            p.hp = (p.hp + 3).min(PLAYER_HP);
                        }
                    }
                    CAT if mob.hp * 2 > max => damage += 6,
                    GOAT if action == CHARGE => {
                        for j in 0..self.mobs.len() {
                            if j != i && shock(&self.mobs[i], &self.mobs[j], ctx.colliders()) {
                                self.hurt_mob(ctx, Killer::Here(id), j, 8);
                            }
                        }
                    }
                    _ => {}
                }
            }
            self.hurt_mob(ctx, Killer::Here(id), i, damage);
        }
    }
}

#[cfg(test)]
mod tests;
