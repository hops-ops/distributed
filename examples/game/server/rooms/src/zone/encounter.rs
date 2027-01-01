//! A run of waves in an arena room, and what its waves leave on the floor.
//! The director in `game_sim` decides; this module tells it what the room
//! sees, wakes and rests the room's own mob slots, and turns a pickup into
//! a fact for the player's Crawler. Outside an arena nothing here runs.
use std::collections::{BTreeMap, HashMap};

use game_sim::mobpit::encounter::{self as rules, Cue, Phase, Run, Seen};
use game_sim::mobpit::Hole;
use game_sim::vesper;
use mobpit_crawler::{LootItemInput, LootReceipt};
use serde::{Deserialize, Serialize};

use super::{
    dist, floor_at, movement, pack_hp, Ctx, Entity, EntityId, FactOutcome, FactSettlement, Killer,
    Mob, MobPit, MobState, PitEvent, PlayerId, Project, Replicated, GROUND_MASK, LAYER_FLOOR,
};

/// Entity ids of what lies on the floor, below the fire patches.
const DROP_ENTITY_BASE: u32 = 700;

/// An item on the floor of a room, for everyone in it.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "loot", id = 7, global, of = Drop)]
pub struct LootView {
    /// Where it lies.
    #[from]
    pub x: f32,
    /// Where it lies.
    #[from]
    pub y: f32,
    /// The ground under it.
    #[from]
    pub z: f32,
    /// Index into the shared item list (`vesper::ITEMS`).
    #[from]
    pub item: u8,
    /// 0 common · 1 uncommon · 2 rare · 3 epic.
    pub rarity: u8,
    /// It has landed and can be taken.
    pub landed: bool,
}

pub(super) struct Drop {
    id: EntityId,
    x: f32,
    y: f32,
    z: f32,
    item: u8,
    /// The run and the wave that dropped it: its identity in the fact.
    serial: u32,
    wave: u8,
    /// The tick it can be taken from.
    lands: u64,
}

impl Entity for Drop {
    fn entity_id(&self) -> EntityId {
        self.id
    }
}

impl Project<LootView> for Drop {
    fn view(&self) -> Option<LootView> {
        Some(LootView::project(
            self,
            LootViewRest {
                rarity: rarity(self.item),
                landed: self.lands == 0,
            },
        ))
    }
}

/// How rare an item is, from the rank that would otherwise unlock it.
pub(super) fn rarity(item: u8) -> u8 {
    match vesper::item_rank(usize::from(item)) {
        0..=2 => 0,
        3 => 1,
        4 => 2,
        _ => 3,
    }
}

/// What one fighter did in the current run.
#[derive(Default)]
struct Tally {
    kills: u16,
    damage: u32,
    loot: u8,
}

/// A pickup whose fact has not settled.
struct Taken {
    principal: String,
    item: u8,
}

#[derive(Default)]
pub(super) struct Encounter {
    /// This room is an arena.
    pub arena: bool,
    run: Run,
    /// The room's own mob slots (guests come after them).
    slots: usize,
    /// Slots the announced wave will wake, as a mask.
    spawns: u16,
    /// Waves cleared in the current run.
    cleared: u8,
    /// Where the last wave mob fell: the drop comes out there.
    fell: (f32, f32),
    pub drops: Vec<Drop>,
    holes: Vec<Hole>,
    /// For how many ticks each living player has stood on the rune, or
    /// [`SPENT`].
    rune: BTreeMap<PlayerId, u16>,
    /// Players who sent a ready frame since the last tick.
    asked: Vec<PlayerId>,
    tallies: BTreeMap<PlayerId, Tally>,
    taken: HashMap<String, Taken>,
}

/// What an arena keeps while it hibernates.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct Saved {
    phase: u8,
    wave: u8,
    timer: u16,
    depth: u8,
    serial: u32,
    cleared: u8,
    drops: Vec<SavedDrop>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SavedDrop {
    x: f32,
    y: f32,
    z: f32,
    item: u8,
    serial: u32,
    wave: u8,
}

/// Stood on the rune when the run last moved on. Standing where one already
/// stood asks for nothing: step off and on again.
const SPENT: u16 = u16::MAX;

/// A mob slot with nothing in it until the director wakes it.
fn rest(m: &mut Mob) {
    m.state = MobState::Dead;
    m.hp = 0;
    m.respawn_at = u64::MAX;
    m.target = None;
    m.follow = None;
}

impl Encounter {
    /// The arena of `room`, if it is one, with its own mobs at rest.
    pub fn new(seed: u32, room: (i32, i32), holes: &[Hole], mobs: &mut [Mob]) -> Self {
        if !rules::arena(seed, room) {
            return Self::default();
        }
        // One archetype for now: every mob of an arena is a grunt.
        for m in mobs.iter_mut() {
            m.tier = 1;
            rest(m);
        }
        Self {
            arena: true,
            slots: mobs.len(),
            holes: holes.to_vec(),
            ..Self::default()
        }
    }

    /// A player said it is ready, from anywhere in the room.
    pub fn ask(&mut self, player: PlayerId) {
        if self.arena && !self.asked.contains(&player) {
            self.asked.push(player);
        }
    }

    pub fn practice_open(&self) -> bool {
        self.arena && !self.run.running()
    }

    /// A wave is in the room: its mobs come for anyone, anywhere in it.
    pub fn hunting(&self) -> bool {
        self.arena && self.run.phase == Phase::Active
    }

    /// What the room's HUD view says about the run: the phase by its page
    /// code, the wave, the mobs left, the wait in quarter seconds, the depth
    /// and the announced slots. All zero outside an arena.
    pub fn view(&self, mobs: &[Mob]) -> [u16; 6] {
        if !self.arena {
            return [0; 6];
        }
        [
            self.run.code().into(),
            self.run.wave.into(),
            alive(mobs).into(),
            self.run.quarters().into(),
            self.run.depth.into(),
            self.spawns,
        ]
    }

    /// A fighter hurt one of the room's own mobs.
    pub fn struck(&mut self, killer: &Killer, m: &Mob, dealt: i32) {
        if !self.run.running() || m.guest {
            return;
        }
        if m.state == MobState::Dead {
            self.fell = (m.x, m.y);
        }
        let Killer::Here(player) = killer else {
            return;
        };
        let tally = self.tallies.entry(*player).or_default();
        tally.damage = tally.damage.saturating_add(dealt.max(0) as u32);
        tally.kills += u16::from(m.state == MobState::Dead);
    }

    pub fn snapshot(&self) -> Option<Saved> {
        self.arena.then(|| Saved {
            phase: self.run.phase as u8,
            wave: self.run.wave,
            timer: self.run.timer,
            depth: self.run.depth,
            serial: self.run.serial,
            cleared: self.cleared,
            drops: self
                .drops
                .iter()
                .map(|d| SavedDrop {
                    x: d.x,
                    y: d.y,
                    z: d.z,
                    item: d.item,
                    serial: d.serial,
                    wave: d.wave,
                })
                .collect(),
        })
    }

    /// Nobody is left in the room: a run does not wait for the next player.
    pub fn abandon(&mut self, mobs: &mut [Mob]) {
        let nobody = Seen {
            alive: 0,
            fighters: 0,
            stepped: false,
        };
        if self.arena && self.run.step(nobody) == Some(Cue::Wipe) {
            self.clear_wave(mobs);
        }
    }

    fn clear_wave(&mut self, mobs: &mut [Mob]) {
        self.spawns = 0;
        mobs.iter_mut().filter(|m| !m.guest).for_each(rest);
    }

    /// After the room restored its mobs. A room wakes empty, so what carries
    /// over is the depth, the run number and what lies on the floor: a run
    /// that was going on is over.
    pub fn restore(&mut self, saved: Saved, mobs: &mut [Mob]) {
        if !self.arena {
            return;
        }
        self.run = Run {
            phase: Phase::from_index(saved.phase).unwrap_or_default(),
            wave: saved.wave,
            timer: saved.timer,
            depth: saved.depth,
            serial: saved.serial,
        };
        self.cleared = saved.cleared;
        self.drops.clear();
        for d in saved.drops.into_iter().take(rules::MAX_DROPS) {
            if usize::from(d.item) < vesper::ITEMS.len() {
                self.lay(d.x, d.y, d.z, d.item, d.serial, d.wave, 0);
            }
        }
        self.abandon(mobs);
    }

    #[allow(clippy::too_many_arguments)]
    fn lay(&mut self, x: f32, y: f32, z: f32, item: u8, serial: u32, wave: u8, lands: u64) {
        if self.drops.len() >= rules::MAX_DROPS {
            self.drops.remove(0);
        }
        let free = (0..rules::MAX_DROPS as u32)
            .find(|n| {
                self.drops
                    .iter()
                    .all(|d| d.id.get() != DROP_ENTITY_BASE + n)
            })
            .unwrap_or(0);
        self.drops.push(Drop {
            id: EntityId(DROP_ENTITY_BASE + free),
            x,
            y,
            z,
            item,
            serial,
            wave,
            lands,
        });
    }
}

/// The room's own mobs that stand.
fn alive(mobs: &[Mob]) -> u8 {
    mobs.iter()
        .filter(|m| !m.guest && m.away.is_none() && m.state != MobState::Dead)
        .count()
        .min(usize::from(u8::MAX)) as u8
}

impl MobPit {
    /// One tick of the arena, after this tick's blows and before the mobs
    /// move.
    pub(super) fn step_encounter(&mut self, ctx: &mut Ctx<'_, Self>) {
        if !self.encounter.arena {
            return;
        }
        let tick = ctx.tick();
        let fighters: Vec<(PlayerId, f32, f32)> = self
            .players
            .iter()
            .filter(|(_, p)| p.dead_until.is_none() && !p.leaving)
            .map(|(id, p)| (*id, p.state.x, p.state.y))
            .collect();
        let mut stepped = false;
        let mut stood = BTreeMap::new();
        for (id, x, y) in &fighters {
            let before = self.encounter.rune.get(id).copied().unwrap_or(0);
            let ticks = if self.fights.engaged(*id) {
                SPENT
            } else if dist((*x, *y), rules::RUNE) <= rules::RUNE_RADIUS {
                before.saturating_add(1)
            } else {
                0
            };
            stood.insert(*id, ticks);
            if ticks == rules::RUNE_TICKS || self.encounter.asked.contains(id) {
                stepped = true;
                // Whoever asks for a fight is no longer just looking around.
                if let Some(p) = self.players.get_mut(id) {
                    p.approach.provoke();
                }
            }
        }
        // The dead and the departed start again from nothing.
        self.encounter.rune = stood;
        self.encounter.asked.clear();
        // The room's own mobs follow the arena's rules: the fallen stay
        // down until a wave wakes them, and nobody walks home to heal.
        for m in self.mobs.iter_mut().filter(|m| !m.guest) {
            match m.state {
                MobState::Dead => m.respawn_at = u64::MAX,
                MobState::Return => {
                    m.state = MobState::Idle;
                    m.wander = (m.x, m.y);
                }
                _ => {}
            }
        }
        let seen = Seen {
            alive: alive(&self.mobs),
            fighters: fighters.len().min(usize::from(u8::MAX)) as u8,
            stepped,
        };
        let cue = self.encounter.run.step(seen);
        if cue.is_some() {
            let on_it = self.encounter.rune.values_mut().filter(|t| **t > 0);
            on_it.for_each(|ticks| *ticks = SPENT);
        }
        if matches!(cue, Some(Cue::Announce(1))) {
            self.encounter.tallies.clear();
            self.encounter.cleared = 0;
        }
        // Whoever stands in a run is one of its fighters, blow or no blow.
        if self.encounter.run.running() {
            for (id, ..) in &fighters {
                self.encounter.tallies.entry(*id).or_default();
            }
        }
        let (seed, room) = (self.room.seed, self.room.room);
        let run = self.encounter.run;
        match cue {
            None => {}
            Some(Cue::Announce(wave)) => {
                self.encounter.spawns =
                    rules::wave_slots(seed, room, run.depth, wave, self.encounter.slots)
                        .into_iter()
                        .fold(0, |mask, slot| mask | 1 << slot);
            }
            Some(Cue::Spawn(_)) => {
                let spawns = std::mem::take(&mut self.encounter.spawns);
                let hp = pack_hp(1, self.world.hood_tier, &self.pack);
                for (slot, m) in self.mobs.iter_mut().filter(|m| !m.guest).enumerate() {
                    if spawns >> slot & 1 == 0 {
                        continue;
                    }
                    m.generation += 1;
                    m.hp = hp;
                    (m.x, m.y) = m.home;
                    m.wander = m.home;
                    m.state = MobState::Idle;
                    m.timer = 0;
                    m.contact = None;
                }
                self.refresh_mob_supports();
            }
            Some(Cue::Cleared(wave)) => {
                self.encounter.cleared = wave;
                self.drop_loot(ctx, wave, tick, &fighters);
                if run.phase == Phase::Victory {
                    self.end_run(ctx, 1);
                }
            }
            Some(Cue::Wipe) => {
                self.encounter.clear_wave(&mut self.mobs);
                self.end_run(ctx, 2);
            }
        }
        self.take_drops(ctx, tick, &fighters);
    }

    /// The cleared wave's item pops out of its last mob, away from whoever
    /// stands nearest.
    fn drop_loot(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        wave: u8,
        tick: u64,
        fighters: &[(PlayerId, f32, f32)],
    ) {
        let (seed, room) = (self.room.seed, self.room.room);
        let serial = self.encounter.run.serial;
        let item = rules::drop_item(seed, room, serial, wave);
        let fell = self.encounter.fell;
        let away = fighters
            .iter()
            .map(|(_, x, y)| (fell.0 - x, fell.1 - y))
            .min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)))
            .filter(|d| d.0.hypot(d.1) > 0.05)
            .map_or((1.0, 0.0), |d| {
                let len = d.0.hypot(d.1);
                (d.0 / len, d.1 / len)
            });
        // Inside the walls, clear of the doorways.
        let reach = movement::HALF - 2.5;
        let landing = [
            (fell.0 + away.0 * rules::DROP_POP).clamp(-reach, reach),
            (fell.1 + away.1 * rules::DROP_POP).clamp(-reach, reach),
        ];
        let [x, y] = ctx
            .colliders()
            .push_out(landing, 0.5, GROUND_MASK & !LAYER_FLOOR);
        // Never into a trench: nobody could fetch it.
        let lost = self
            .encounter
            .holes
            .iter()
            .any(|h| x > h.x0 - 0.8 && x < h.x1 + 0.8 && y > h.y0 - 0.8 && y < h.y1 + 0.8);
        let (x, y) = if lost { rules::RUNE } else { (x, y) };
        let z = floor_at(self.movement.ground(), x, y);
        self.encounter
            .lay(x, y, z, item, serial, wave, tick + rules::DROP_TICKS);
    }

    /// Whoever walks over what has landed owns it, once the Crawler says so.
    fn take_drops(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        tick: u64,
        fighters: &[(PlayerId, f32, f32)],
    ) {
        let mut at = 0;
        while at < self.encounter.drops.len() {
            let drop = &mut self.encounter.drops[at];
            if drop.lands > tick {
                at += 1;
                continue;
            }
            drop.lands = 0;
            let taker = fighters
                .iter()
                .map(|(id, x, y)| (*id, dist((*x, *y), (drop.x, drop.y))))
                .filter(|(_, d)| *d <= rules::PICKUP_RADIUS)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((player, _)) = taker else {
                at += 1;
                continue;
            };
            let (item, serial, wave) = (drop.item, drop.serial, drop.wave);
            // The drop names the fact, so a retry or a restored room cannot
            // grant it twice. Through the backlog: never refused for load.
            let queued = ctx
                .fact_with_key(&LootItemInput { item }, &[&"drop", &serial, &wave])
                .ok()
                .and_then(|fact| {
                    let key = fact.key().to_string();
                    ctx.queue_fact_for(player, fact).ok().map(|()| key)
                });
            let Some(key) = queued else {
                // No sink for this player now: it stays where it is.
                drop.lands = tick + rules::DROP_TICKS;
                at += 1;
                continue;
            };
            self.encounter.drops.remove(at);
            let principal = self
                .players
                .get(&player)
                .map(|p| p.principal.clone())
                .unwrap_or_default();
            self.encounter.taken.insert(key, Taken { principal, item });
            self.encounter.tallies.entry(player).or_default().loot += 1;
            ctx.send(
                player,
                &PitEvent::Loot {
                    item,
                    rarity: rarity(item),
                    status: "picked".into(),
                },
            );
        }
    }

    /// Tell every fighter of the run how it went (1 victory, 2 wipe).
    fn end_run(&mut self, ctx: &mut Ctx<'_, Self>, outcome: u8) {
        let run = self.encounter.run;
        for (player, tally) in &self.encounter.tallies {
            if !self.players.contains_key(player) {
                continue;
            }
            ctx.send(
                *player,
                &PitEvent::Run {
                    outcome,
                    waves: self.encounter.cleared,
                    depth: run.depth,
                    kills: tally.kills,
                    damage: tally.damage,
                    loot: tally.loot,
                },
            );
        }
    }

    /// The Crawler answered a pickup: the item is owned, and can be worn.
    pub(super) fn settle_loot(&mut self, ctx: &mut Ctx<'_, Self>, settlement: FactSettlement) {
        let Some(Taken { principal, item }) = self.encounter.taken.remove(&settlement.key) else {
            return;
        };
        let Some(id) = self.player_by_principal(&principal) else {
            return;
        };
        let receipt = match settlement.outcome {
            FactOutcome::Committed(r) => r.payload_as::<LootReceipt>().ok(),
            FactOutcome::Failed { .. } => None,
        };
        let status = match &receipt {
            Some(r) if r.crawler == principal && r.new => "owned",
            Some(r) if r.crawler == principal => "kept",
            _ => "failed",
        };
        if let (Some(r), Some(p)) = (
            receipt.filter(|_| status != "failed"),
            self.players.get_mut(&id),
        ) {
            p.wardrobe.looted(ctx, id, r.loot, r.kills);
        }
        ctx.send(
            id,
            &PitEvent::Loot {
                item,
                rarity: rarity(item),
                status: status.into(),
            },
        );
    }

    /// The run for tests and tooling: phase, wave and wave mobs alive.
    pub fn run(&self) -> Option<(u8, u8, u8)> {
        self.encounter.arena.then(|| {
            let run = self.encounter.run;
            (run.phase as u8, run.wave, alive(&self.mobs))
        })
    }

    /// What lies on the floor: where, which item, and whether it landed.
    pub fn drops(&self) -> Vec<(f32, f32, u8, bool)> {
        self.encounter
            .drops
            .iter()
            .map(|d| (d.x, d.y, d.item, d.lands == 0))
            .collect()
    }
}
