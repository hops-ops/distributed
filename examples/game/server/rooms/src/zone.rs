//! One Mob Pit room: authoritative melee combat at 30 Hz.
//!
//! Each room keeps its [`RoomMovement`] for the lifetime of an activation.
//! The client runs the same movement code through [`pit_step`] in Wasm.
//! Combat is server-only. Entities
//!
//! | kind | ids | fields |
//! |---|---|---|
//! | 1 `player` | 1000 + player | x y vx vy dash cd (predicted) · name hp face swing level dead shot combo defense |
//! | 2 `mob`    | 1..=12 | x y face tier hp state tele |
//! | 3 `pillar` | 100 + i | x y r (global) |
//! | 4 `pit`    | 900 | pending committed backlog tickMs tickMaxMs kills (global) |
//!
//! The room's mobs come from its seeded layout ([`rooms::pit_room`]: tiers and
//! homes); the rest of a room is the Arena floor with a doorway in the
//! middle of each wall. The rooms tile one continuous world (room `(x, y)`
//! at `(x, y) × ROOM_SIZE`): a doorway is a passage the predicted step walks
//! through, and a player [`HYSTERESIS`](game_sim::mobpit::HYSTERESIS) past
//! the wall line is handed to the neighbouring room ([`Ctx::handoff`],
//! carrying its [`MoveState`] in the neighbour's frame: the same world
//! point and velocity); the client follows the Handoff to the next room's
//! zone, wherever it runs, and draws it where it always was.
//!
//! Mob state machine (deterministic, zone RNG only for wander targets):
//! `idle` (wander near home) → `chase` (living player within aggro radius or
//! hit by one) → `windup` (in reach: stand still, telegraph ring for 0.8 s) →
//! damage everyone inside the ring → `recover` (0.6 s) → `chase`; beyond the
//! leash or target dead → `return` home → `idle`. Dead mobs respawn after 4 s
//! with a new generation.
//!
//! A kill emits a typed fact **without awaiting storage**: the Crawler
//! cell command's own input, `RecordKillInput { mob, tier, name, companion }`, keyed by
//! `m{mob}` and its generation and emitted for the killer (the host binds
//! the verified principal; the cell decides the XP). The settlement arrives
//! in [`Zone::on_fact_settled`] on a later tick and is pushed to the killer
//! as [`PitEvent::Saved`] + [`PitEvent::Profile`].
//!
//! **Hibernation.** [`Zone::hibernate`] keeps every mob (position, HP,
//! state, generation, respawn timer) and the room's kill count; a room that
//! wakes up restores them ([`Zone::on_restore`]) and tells joining players
//! ([`PitEvent::Hello::restored`]).
//!
//! **Coming back.** A reloaded page (a fresh ticket for a slot its
//! principal still holds) takes over the same body ([`Zone::on_rejoin`]
//! re-greets it). When a slot ends (closed page, grace expired, kicked) the
//! room parks the player's place and HP by verified principal; the
//! snapshot keeps the parked players and the connected ones, so a fresh
//! join after the room slept, or after celld restarted, resumes there
//! instead of at a spawn point. Nothing is written per tick.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use distributed_game::collide::{bounce, Colliders, Ray};
use distributed_game::rewind::{Historic, RewindFrame, ShotTiming};
use distributed_game::{
    schema, ConsumePolicy, Ctx, Entities, Entity, EntityId, EntitySchema, FactOutcome,
    FactSettlement, GameEvent, GameInput, GameRecord, GameSurface, InputCreditState, InputCredits,
    LeaveReason, ObserverId, Origin, PlayerId, Project, Replicated, TransferIds, VerifiedPrincipal,
    View, Viewer, WorldView, Zone, ZoneSender,
};
use game_sim::arena::{self as movement, PLAYER_RADIUS};
use game_sim::mobpit::airfield as flight;
use game_sim::mobpit::PitState as MoveState;
use game_sim::mobpit::{
    self as rooms, admissible_with_open, borough_of, hood_of, pair_shard, parse_room, pit_world,
    room_zone, FieldGuideFn, FloorPatchFn, LaserHit, LaserPathFn, PitRoomContext, PitRoomFn,
    RoomMovement, RoomTerrainFn, RoomsInReachFn, StormChartFn, TellPiecesFn, WaysOutFn, BOSS_TIER,
    GROUND_MASK, LASER_BOUNCES, LASER_ENDS, LASER_MASK, LASER_RANGE, LAYER_FLOOR, LAYER_PIECE,
};
use game_sim::mobpit::{
    city,
    ruin::Strike,
    street::{Drive, Vehicle},
};
use game_sim::vesper::SWORD;
use mobpit_crawler::{level_floor, KillReceipt, RecordKillInput};
use mobpit_tiers::{BossDefeatedInput, WEATHER};
use serde::{Deserialize, Serialize};

pub use game_sim::mobpit::{pit_step, PitInput, PitStep};

/// Entity id of the stats entity (the zone's own HUD view).
pub const PIT_ENTITY: EntityId = EntityId(900);
/// Stable IDs for the room's 100 fuel cells, below its HUD and players.
const FIRE_PATCH_ENTITY_BASE: u32 = 800;

/// A player: the predicted [`MoveState`] (the Arena capsule plus a jump's
/// height, `game_sim::mobpit::PitState`) plus server-owned combat
/// state.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "player", id = 1, priority = 2.0, of = Player)]
pub struct PlayerView {
    /// Position x (room-local; past ±HALF in a doorway passage). A
    /// misprediction eases out over 150 ms; a jump over 2 m (a respawn) is
    /// a cut, never a slide.
    #[field_type(flight::POSITION)]
    #[correct(ease = 150, snap_above = 2.0)]
    #[from(state.x)]
    pub x: f32,
    /// Position y.
    #[field_type(flight::POSITION)]
    #[correct(ease = 150, snap_above = 2.0)]
    #[from(state.y)]
    pub y: f32,
    /// Velocity x.
    #[field_type(flight::VELOCITY)]
    #[correct(snap)]
    #[from(state.vx)]
    pub vx: f32,
    /// Velocity y.
    #[field_type(flight::VELOCITY)]
    #[correct(snap)]
    #[from(state.vy)]
    pub vy: f32,
    /// Remaining dash frames.
    #[correct(snap)]
    #[from(state.dash)]
    pub dash: u8,
    /// Remaining dash cooldown frames.
    #[correct(snap)]
    #[from(state.cd)]
    pub cd: u8,
    /// Height above the floor (a jump).
    #[field_type(flight::ELEVATION)]
    #[correct(ease = 100)]
    #[from(state.z)]
    pub z: f32,
    /// Vertical velocity.
    #[field_type(flight::VELOCITY)]
    #[correct(snap)]
    #[from(state.vz)]
    pub vz: f32,
    /// Ticks off walkable ground (coyote time).
    #[correct(snap)]
    #[from(state.air)]
    pub air: u8,
    /// Jump buffer ticks left.
    #[correct(snap)]
    #[from(state.buf)]
    pub buf: u8,
    /// Jump held last tick.
    #[correct(snap)]
    #[from(state.held)]
    pub held: bool,
    /// Quantized water stage, ice and current under the capsule.
    #[correct(snap)]
    #[from(state.ambient)]
    pub ambient: u32,
    /// Movement through water or over ice and the action button latch.
    #[correct(snap)]
    #[from(state.travel)]
    pub travel: u8,
    /// Vehicle identity, heading, steering and signals.
    #[correct(snap)]
    #[from(state.drive)]
    pub drive: u32,
    /// Collision damage follows the vehicle across changes of driver.
    #[correct(snap)]
    #[from(state.dents)]
    pub dents: u32,
    /// Display name.
    #[priority(0.2)]
    #[correct(replace)]
    #[from]
    pub name: String,
    /// Hit points.
    #[correct(replace)]
    pub hp: u8,
    /// Facing (rad).
    #[angle(bits = 8)]
    #[correct(replace)]
    #[from]
    pub face: f32,
    /// Swing animation frames left.
    #[correct(replace)]
    pub swing: u8,
    /// Level (from the durable cell).
    #[correct(replace)]
    pub level: u16,
    /// Waiting to respawn.
    #[correct(replace)]
    pub dead: bool,
    /// Low to high bytes hold the bow animation, melee combo and defence.
    #[correct(replace)]
    pub combat: u32,
    /// Confirmed Vesper appearance and the equipped slots. Owners can
    /// preview other choices locally, but peers only see committed changes.
    #[correct(replace)]
    pub look: u32,
    #[correct(replace)]
    pub gear: u32,
    #[correct(replace)]
    pub physique: u32,
    /// Four directional wounds, soil, soot, water and exertion.
    #[correct(replace)]
    pub condition: u32,
    /// Only the currently visible garments and equipment.
    #[correct(replace)]
    pub wear: u32,
    /// Low three bits select recall, hawk, owl, dog, cat or goat.
    /// Bits 3–4 select the coat, 5–6 the equipped charm and 7 its master trim.
    #[correct(replace)]
    pub pet: u8,
    /// Action and ticks, cooldown and guard seconds, heading and locomotion.
    #[correct(replace)]
    pub pet_status: u32,
    /// Dive target or position relative to the owner. See companion::GroundPose.
    #[correct(replace)]
    pub pet_offset: u32,
    /// Airfield controls, only nonzero on the islands.
    #[correct(snap)]
    pub motor: u32,
    /// Attitude, course and boarding as three little-endian words while flying.
    /// Keeping these together leaves room for all 32 change bits.
    #[correct(snap)]
    pub instruments: Vec<u8>,
}

impl PlayerView {
    pub fn shot(&self) -> u8 {
        self.combat as u8
    }
    pub fn combo(&self) -> u8 {
        (self.combat >> 8) as u8
    }
    pub fn defense(&self) -> u8 {
        (self.combat >> 16) as u8
    }
}

/// A mob (dead mobs are not replicated).
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "mob", id = 2, of = Mob)]
pub struct MobView {
    /// Position x.
    #[quant(min = -movement::HALF, max = movement::HALF, bits = 14)]
    #[from]
    pub x: f32,
    /// Position y.
    #[quant(min = -movement::HALF, max = movement::HALF, bits = 14)]
    #[from]
    pub y: f32,
    /// Facing (rad).
    #[angle(bits = 8)]
    #[from]
    pub face: f32,
    /// 1 grunt · 2 brute · 3 elite.
    #[from]
    pub tier: u8,
    /// HP percent.
    pub hp: u8,
    /// 0 idle · 1 chase · 2 windup · 3 recover · 4 return.
    pub state: u8,
    /// Telegraph progress 0..=255 during a windup.
    pub tele: u8,
    /// A visitor's home copy: `side << 16 | home id` (side 1 east · 2 west
    /// · 3 north · 4 south of this room); 0 for the room's own mobs. Rooms
    /// stream independently, so a viewer watching both rooms can briefly
    /// hold the home copy after the visitor appears: it draws the visitor
    /// and hides the copy this names.
    pub from: u32,
    /// Authoritative feet elevation, on land, ice or buoyant water support.
    #[field_type(rooms::HEIGHT)]
    #[from(support.z)]
    pub z: f32,
    /// Shared travel modes: FOOT, SWIM or ICE.
    #[from(support.travel)]
    pub travel: u8,
}

/// A pillar of the floor (visible everywhere).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pillar {
    /// Entity id (100 + index).
    pub id: EntityId,
    /// Centre x.
    pub x: f32,
    /// Centre y.
    pub y: f32,
    /// Radius.
    pub r: f32,
}

impl Pillar {
    /// The obstacles of a room's seeded layout.
    pub fn of(obstacles: &[game_sim::mobpit::Obstacle]) -> Vec<Pillar> {
        obstacles
            .iter()
            .enumerate()
            .map(|(i, o)| Pillar {
                id: EntityId(100 + i as u32),
                x: o.x,
                y: o.y,
                r: o.r,
            })
            .collect()
    }
}

impl Entity for Pillar {
    fn entity_id(&self) -> EntityId {
        self.id
    }
}

/// A pillar, projected as is.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "pillar", id = 3, global, of = Pillar)]
pub struct PillarView {
    /// Centre x.
    #[from]
    pub x: f32,
    /// Centre y.
    #[from]
    pub y: f32,
    /// Radius.
    #[from]
    pub r: f32,
}

/// PlayerView already uses all 32 change bits. A separate row for each
/// equipped player lets the usual delta stream elide holstered weapons.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "hands", id = 9, global)]
pub struct HandsView {
    pub owner: u32,
    /// Publish pose and ammunition together, even on a weapon swap.
    pub weapon: Vec<u8>,
}

/// Room numbers for the HUD (global), projected from the zone itself.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "pit", id = 4, global, of = MobPit)]
pub struct PitView {
    /// Unix second of the authoritative weather observation.
    pub epoch: u32,
    /// Last directed strike on the landmark tree, or zero.
    pub strike: u32,
    /// Three garden plots and the orchard, normalized bytes.
    pub crops: u32,
    /// Broken ice cells on the south and north halves of the room.
    pub cracks_lo: u32,
    pub cracks_hi: u32,
    /// Active workshop phase and metal heat.
    pub workshop: u32,
    /// One printable symbol per affected fuel cell, empty when pristine.
    pub woodland: String,
    /// Facts emitted and not settled.
    pub pending: u16,
    /// Settlements received.
    pub committed: u32,
    /// Facts waiting for backpressure to clear.
    pub backlog: u16,
    /// Tick interval EMA (ms).
    pub tick_ms: f32,
    /// Longest tick interval of the last 30 ticks (ms).
    pub tick_max_ms: f32,
    /// Mobs killed in this room (kept across hibernation).
    pub kills: u32,
    /// Where an arena's run stands, as an index into the generated
    /// `RUN_PHASES`. Zero in a room that is not an arena.
    pub run: u8,
    /// The current wave, from 1.
    pub wave: u8,
    /// Wave mobs still standing.
    pub left: u8,
    /// Quarter seconds until the announced wave arrives or the breather ends.
    pub wait: u8,
    /// Victories in a row in this arena: each makes the waves bigger.
    pub depth: u8,
    /// The mob slots the announced wave will wake, as a mask.
    pub spawns: u16,
    /// Active firebrand paths, empty when no embers are in flight.
    pub airborne: String,
    /// Persistent species, remaining sow windows and fresh seedlings.
    pub plantings: u32,
    /// Sparse fire revision, quarter-second time and current membership.
    pub fireline: String,
    /// How many parts of the room's building are told ([`RuinView`]). Who comes
    /// late gets them over some patches.
    pub ruin: u16,
    /// How many parts there are of what players built ([`CampView`]).
    pub built: u16,
    /// Two bits of damage per addressable city member.
    pub city_damage: Vec<u8>,
    /// Compact curb inventory. An occupied vehicle rides in its player's row.
    pub parking: Vec<u8>,
    /// Changes to the crowd's timetable and short-lived street impacts.
    pub street: Vec<u8>,
    /// Sparse vehicle interactions by player entity. See seating::cabins.
    pub cabins: Vec<u8>,
    /// Settled voxel runs beneath this room, empty on untouched ground.
    pub earth: Vec<u8>,
    /// Measured water surfaces over edited beds and connected ponds.
    pub pools: Vec<u8>,
}

/// One authoritative four-metre patch in the room's current fireline.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "firePatch", id = 5, global)]
pub struct FirePatchView {
    /// The versioned patch state, including its authoritative time.
    pub data: String,
}

/// What stands no longer of a part of the room's building. Each blow changes one
/// or two of them, and nobody is sent the others again.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "ruin", id = 11, global)]
pub struct RuinView {
    /// One of what `masonry::wire::pack_damage` makes. Put together in the order of
    /// their ids they are the damage of all.
    pub damage: Vec<u8>,
}

/// Some of what players built in the room.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "camp", id = 12, global)]
pub struct CampView {
    /// Some of `game_sim::mobpit::camp::Built::records`. Put together in the order of
    /// their ids they are all of it.
    pub records: Vec<u8>,
}

/// Stones that came out of a wall together. They move as one.
#[derive(Debug, Clone, PartialEq, Replicated)]
#[replicated(kind = "loose", id = 6, global)]
pub struct LooseView {
    /// Which stones, and what is left of them (`masonry::wire::pack`).
    pub pieces: Vec<u8>,
    /// It lies still: it can be stood on.
    pub still: bool,
    /// Centre of mass, room-local.
    #[field_type(ruin::LOOSE_POS)]
    pub x: f32,
    /// Centre y.
    #[field_type(ruin::LOOSE_POS)]
    pub y: f32,
    /// Centre height.
    #[field_type(ruin::LOOSE_POS)]
    pub z: f32,
    /// How it is turned since it stood: a quaternion.
    #[field_type(ruin::LOOSE_TURN)]
    pub qx: f32,
    /// Its y.
    #[field_type(ruin::LOOSE_TURN)]
    pub qy: f32,
    /// Its z.
    #[field_type(ruin::LOOSE_TURN)]
    pub qz: f32,
    /// Its w.
    #[field_type(ruin::LOOSE_TURN)]
    pub qw: f32,
}

/// A player's durable progress (from the cell on join, after each settlement).
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct Profile {
    /// Total XP.
    pub xp: u64,
    /// Level.
    pub level: u32,
    /// Kills.
    pub kills: u32,
    /// First XP of the level.
    pub level_xp: u64,
    /// First XP of the next level.
    pub next_level_xp: u64,
    /// `"cell"` (loaded on join) or `"settled"` (after a kill committed).
    pub source: String,
}

/// One surface or body a round met.
#[derive(Debug, Clone, Copy, Default, PartialEq, GameRecord)]
pub struct ArmsHit {
    /// Which round of the volley.
    pub round: u8,
    /// 0 spent in the air · 1 solid · 2 water · 3 reflected here · 4 walker
    /// · 5 player · 6 mob · 7 left the surface or body before it, which it
    /// passed through (ARMS-REQ-016). A round goes on after a hit of kind 7 and
    /// after a reflection; any other kind is where it ended.
    pub kind: u8,
    /// 0 torso · 1 head · 2 limb of a body without regions (a creature) ·
    /// 3 left arm · 4 right arm · 5 left leg · 6 right leg
    /// (`game_sim::mobpit::arms::regions::Part`).
    pub zone: u8,
    /// What the round struck (`game_sim::mobpit::arms::surface::Stuff`): 0 stone · 1 metal
    /// · 2 wood · 3 earth · 4 water · 5 flesh. Always flesh on a body, water
    /// for kind 2, stone for anything untagged; 0 in the air. Never above 5.
    pub material: u8,
    /// Points taken.
    pub damage: u8,
    /// The body went down.
    pub down: bool,
    /// Walker route id, player entity or mob entity.
    pub target: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub nx: f32,
    pub ny: f32,
    pub nz: f32,
}
/// Mob Pit's events.
#[derive(Debug, Clone, PartialEq, GameEvent)]
pub enum PitEvent {
    /// Only the requesting player sees why a move could not go ahead.
    #[game_event(id = 26)]
    FightRefused { reason: u8 },
    /// Scores and round clock are independent of a player's PvE health.
    #[game_event(id = 20)]
    Duel {
        phase: u8,
        round: u8,
        mode: u8,
        fighters: Vec<MatchFighter>,
        names: Vec<String>,
        score: Vec<u8>,
        took: u8,
        ms: u32,
        limit: u8,
    },
    #[game_event(id = 21)]
    MatchRefused { reason: u8, limit: u8 },
    /// Synchronise moving range targets. One bit per fallen silhouette.
    #[game_event(id = 22)]
    RangeState { tick: u32, fallen: u8 },
    #[game_event(id = 23)]
    RangeHit {
        by: u32,
        shot: u16,
        round: u8,
        target: u8,
        zone: u8,
        damage: u8,
        down: bool,
        distance: u16,
        time: u16,
    },

    /// A close strike in a match. Its health stays on the board.
    #[game_event(id = 24)]
    Bash {
        by: u32,
        x: f32,
        y: f32,
        z: f32,
        hit: ArmsHit,
    },
    /// Live impact only. Joining observers get the settled ground in PitView.
    #[game_event(id = 16)]
    Blast {
        x: f32,
        y: f32,
        z: f32,
        /// How many times as large as that of an impact charge.
        size: f32,
    },
    /// Start or end of a smoke cloud. Send its current age to late arrivals.
    #[game_event(id = 19)]
    Smoke {
        by: u32,
        cloud: u16,
        what: u8,
        x: f32,
        y: f32,
        z: f32,
        age: u16,
    },
    /// A volley at launch (step zero) or its later contacts.
    #[game_event(id = 17)]
    Gunfire {
        /// Launch room for a visiting round. Empty in its own room.
        source: String,
        by: u32,
        shot: u16,
        slot: u8,
        parts: u8,
        step: u8,
        x: f32,
        y: f32,
        z: f32,
        dx: f32,
        dy: f32,
        dz: f32,
        hits: Vec<ArmsHit>,
    },
    /// Grenade state changes. Clients integrate between these with the shared gravity step.
    #[game_event(id = 18)]
    Thrown {
        by: u32,
        grenade: u16,
        kind: u8,
        what: u8,
        step: u16,
        x: f32,
        y: f32,
        z: f32,
        vx: f32,
        vy: f32,
        vz: f32,
        on: u32,
        hits: Vec<ArmsHit>,
    },
    /// Private inventory and edit acknowledgement, addressed to its owner.
    #[game_event(id = 13)]
    Wardrobe {
        look: u32,
        gear: u32,
        physique: u32,
        revision: u32,
        rank: u8,
        status: String,
        /// What may be worn: a mask over the shared item list, from rank
        /// and from loot.
        owned: u16,
    },
    /// A run in this arena ended, to each of its fighters.
    #[game_event(id = 14)]
    Run {
        /// 1 victory · 2 wipe.
        outcome: u8,
        /// Waves cleared.
        waves: u8,
        /// Victories in a row before this run.
        depth: u8,
        /// This fighter's kills in the run.
        kills: u16,
        /// Damage this fighter dealt in the run.
        damage: u32,
        /// Items this fighter picked up in the run.
        loot: u8,
    },
    /// An item this player walked over: `picked` at once, then `owned` (new),
    /// `kept` (it had one) or `failed` when its Crawler answered.
    #[game_event(id = 15)]
    Loot {
        /// Index into the shared item list.
        item: u8,
        /// 0 common · 1 uncommon · 2 rare · 3 epic.
        rarity: u8,
        status: String,
    },
    /// An action on the landscape was acknowledged by the room.
    #[game_event(id = 12)]
    Activity {
        /// A short player-facing account of the effect.
        message: String,
    },
    /// To a joining player.
    #[game_event(id = 1)]
    Hello {
        /// Own entity id.
        entity: u32,
        /// Floor half extent (m).
        half: f32,
        /// Melee reach (m).
        attack_range: f32,
        /// Cosine of the half cone angle.
        attack_arc_cos: f32,
        /// Room x.
        room_x: i32,
        /// Room y.
        room_y: i32,
        /// World seed of the rooms.
        seed: u32,
        /// Convert this connection's monotonic server clock to the world
        /// clock used by moving pedestrians without sending a time each tick.
        clock_origin_ms: u64,
        /// This activation of the room restored a hibernated snapshot.
        restored: bool,
        /// Mobs killed in this room so far.
        room_kills: u32,
        /// Interest radius (m): what the room replicates around the player.
        view_radius: f32,
    },
    /// Durable progress.
    #[game_event(id = 2)]
    Profile(Profile),
    /// Private XP in species order. Rejected is zero except when the cell
    /// could not confirm the named animal's equipment. Earned distinguishes
    /// a new award from a saved roster arriving during admission.
    #[game_event(id = 25)]
    Training {
        xp: Vec<u8>,
        rejected: u8,
        earned: bool,
    },
    /// Broadcast the tick a mob dies (the fact is only queued).
    #[game_event(id = 3)]
    Kill {
        /// Fact key.
        key: String,
        /// Mob entity id.
        mob: u32,
        /// Mob tier.
        tier: u8,
        /// Where it died.
        x: f32,
        /// Where it died.
        y: f32,
        /// Killer entity id.
        killer: u32,
        /// Killer display name.
        killer_name: String,
    },
    /// To the killer when its fact settled.
    #[game_event(id = 4)]
    Saved {
        /// Fact key.
        key: String,
        /// Committed.
        ok: bool,
        /// The cell recognised the key (replayed receipt).
        replayed: bool,
        /// XP credited by this kill (decided by the cell).
        xp: u32,
        /// Total XP after it.
        total_xp: u64,
        /// Kills after it.
        kills: u32,
        /// Level after it.
        level: u32,
        /// Time from emit to settlement (ms).
        waited_ms: u32,
        /// Where the mob died.
        x: f32,
        /// Where the mob died.
        y: f32,
        /// Failure, if any.
        error: Option<String>,
        /// Commit attempts (failures).
        attempts: u32,
    },
    /// To a player that died.
    #[game_event(id = 6)]
    Died {
        /// Respawn delay (ms).
        respawn_ms: u32,
    },
    /// The world above the room (its hood, borough and city): on join and
    /// whenever it changes.
    #[game_event(id = 7)]
    World(WorldTiers),
    /// The verdict of one ranged shot (to the shooter).
    #[game_event(id = 9)]
    Shot {
        /// Client shot id.
        shot: u16,
        /// Mob hit.
        hit: Option<u32>,
        /// Lag compensation used.
        compensated: bool,
        /// Rewind applied (ms, 0 without compensation).
        age_ms: f32,
        /// Rewind the shooter asked for (ms).
        requested_age_ms: f32,
        /// Limited by the clamp or the stored history.
        clamped: bool,
        /// Where the laser stopped (room-local).
        x: f32,
        /// Where the laser stopped.
        y: f32,
        /// Where the laser stopped (height).
        z: f32,
        /// Each surface it met in order, with its normal (the last one is
        /// the mob it hit, if any), for the beam and the impact marks.
        path: Vec<LaserHit>,
    },
    /// A laser beam in this room, to everyone who watches it: where it began,
    /// what it met, where it stopped. It is another player's, or it came in from
    /// the room next door (a shot through an open side or a doorway).
    #[game_event(id = 11)]
    Beam {
        /// The shooter's shot id (its own room's [`PitEvent::Shot`]).
        shot: u16,
        /// The shooter's name.
        by: String,
        /// Where it began (room-local).
        x: f32,
        /// Where it began.
        y: f32,
        /// Where it began (height).
        z: f32,
        /// Surfaces it met, as in [`PitEvent::Shot::path`].
        path: Vec<LaserHit>,
        /// Where it stopped (room-local).
        end_x: f32,
        /// Where it stopped.
        end_y: f32,
        /// Where it stopped (height).
        end_z: f32,
        /// Mob hit (this room's entity id).
        hit: Option<u32>,
    },
    /// To a player whose client runs older content than the room (a live
    /// content update happened): only the entrance (a gate) lets it through,
    /// and reloads it there. Sent when it tries another doorway.
    #[game_event(id = 10)]
    Stale {
        /// The gate room (`pit.0.0`).
        gate: String,
        /// The world's content version.
        version: String,
    },
    /// The hood's boss fell here.
    #[game_event(id = 8)]
    BossDown {
        /// Display name of the slayer.
        by: String,
        /// The hood's tier now.
        hood_tier: u32,
    },
}

/// Four additional packed wear words for a room load or signed handoff.
/// Do not expose the contents of the full closet in the peer snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, GameRecord)]
pub struct WearBank {
    a: u32,
    b: u32,
    c: u32,
    d: u32,
}

impl From<[u32; 4]> for WearBank {
    fn from([a, b, c, d]: [u32; 4]) -> Self {
        Self { a, b, c, d }
    }
}

impl From<WearBank> for [u32; 4] {
    fn from(v: WearBank) -> Self {
        [v.a, v.b, v.c, v.d]
    }
}

/// The tiers above a room, as its players see them.
#[derive(Debug, Clone, Default, PartialEq, GameRecord)]
pub struct WorldTiers {
    /// Hood x.
    pub hood_x: i32,
    /// Hood y.
    pub hood_y: i32,
    /// Times the hood's boss fell: how much tougher its rooms are.
    pub hood_tier: u32,
    /// The hood's boss is down.
    pub boss_down: bool,
    /// Who felled it last.
    pub last_by: String,
    /// Borough x.
    pub borough_x: i32,
    /// Borough y.
    pub borough_y: i32,
    /// Bosses down in the borough (of 9).
    pub borough_bosses_down: u32,
    /// The borough's weather (index into `WEATHER`).
    pub weather: u8,
    /// Hoods of the borough whose boss is down (`hx.hy`).
    pub hoods_down: Vec<String>,
    /// The borough's world event (`invasion`, `frenzy`, `blessing`; empty
    /// when none), scheduled by its cell.
    pub event: String,
    /// When the event ends (Unix ms, 0 when none).
    pub event_until_ms: u64,
    /// Bosses down across the city.
    pub city_bosses_down: u32,
    /// The city's banner.
    pub banner: String,
}

/// What services deliver into a room.
#[derive(Debug, Clone, PartialEq, GameEvent)]
pub enum PitMessage {
    /// Last sampled surface and cumulative liquid on an active pond edge.
    #[game_event(id = 27)]
    WaterEdge {
        seed: u32,
        sent: u64,
        lanes: Vec<rooms::earth::Share>,
    },
    /// The current ground and water connections along a shared side.
    #[game_event(id = 22)]
    Passage(crate::seams::PassageSoil),
    /// What is left of the walls of stones on a shared side, on the ground there.
    #[game_event(id = 23)]
    Wall(crate::seams::WallNews),
    /// A blow or a charge next door that reaches the stones here.
    #[game_event(id = 24)]
    Blow(fence::BlowNextDoor),
    /// A committed or failed kill in another room, on behalf of the killer.
    #[game_event(id = 20)]
    KillSettled(KillUpdate),
    /// A firearm chord crossing a shared edge on behalf of its shooter.
    #[game_event(id = 19)]
    GunLeg(GunLeg),
    /// Advance notice for a local driver deciding whether to turn across a lane.
    #[game_event(id = 21)]
    Approach(ApproachingVehicle),
    /// A contact face from the cardinal room identified by the envelope.
    #[game_event(id = 17)]
    FireContact(crate::seams::FireContact),
    /// One local douse whose radius touches this live neighbouring room.
    #[game_event(id = 18)]
    FireDouse {
        /// Centre in the sending room's local frame.
        x: f32,
        /// Centre in the sending room's local frame.
        y: f32,
        /// The authority quarter in which water landed.
        tick: u64,
        /// Distinguishes multiple douses by this owner at the same time.
        serial: u16,
    },
    /// Durable ecology view from the destination cell, read on wake and
    /// pushed after writes. Only the internal service path accepts this.
    #[game_event(id = 16)]
    SeamView {
        fractures: Vec<crate::seams::Fracture>,
        embers: Vec<crate::seams::Ember>,
        soil: Vec<crate::seams::PassageSoil>,
        walls: Vec<crate::seams::WallNews>,
    },
    /// A load-bearing plate in the shared doorway apron broke. Its
    /// absolute expiry applies at the owner and every overlapping room.
    #[game_event(id = 15)]
    IceFracture {
        /// Canonical east-west room coordinate.
        x: i32,
        /// Canonical north-south room coordinate.
        y: i32,
        /// Plate within the owner's ice survey.
        cell: u8,
        /// Unix second at which the opening refreezes.
        until: u32,
    },
    /// A burning particle arrived at one lane of a shared room edge.
    #[game_event(id = 14)]
    Ember {
        /// Transverse fuel cell along the shared boundary.
        lane: u8,
        /// Remaining downstream relays.
        hops: u8,
        /// Unix second of departure.
        sent: u32,
    },
    /// A player's durable progress, read from its Crawler cell after it
    /// joined (off the tick).
    #[game_event(id = 1)]
    Loaded {
        /// The player's verified principal.
        principal: String,
        /// Total XP.
        xp: u64,
        /// Level.
        level: u32,
        /// Kills.
        kills: u32,
        revision: u32,
        look: u32,
        gear: u32,
        physique: u32,
        companion: u8,
        companion_stamp: u64,
        companion_ready_ms: u64,
        bonds: mobpit_crawler::training::Bonds,
        wear_version: u32,
        marked_ms: u64,
        marks: u32,
        cloth: u32,
        armor: u32,
        /// Items picked up, a mask over the shared item list.
        loot: u16,
        pieces: WearBank,
    },
    /// The tiers above the room, read from their cells (off the tick).
    #[game_event(id = 2)]
    World(WorldTiers),
    /// The same without the city (not read this round: kept as it was).
    #[game_event(id = 3)]
    WorldKeepCity(WorldTiers),
    /// The room's hood, pushed by its cell (or re-read).
    #[game_event(id = 4)]
    Hood {
        /// Times its boss fell.
        tier: u32,
        /// Its boss is down.
        boss_down: bool,
        /// Who felled it last.
        last_by: String,
    },
    /// The room's borough, pushed by its cell (or re-read).
    #[game_event(id = 5)]
    Borough {
        /// Bosses down in the borough.
        bosses_down: u32,
        /// Weather (index into `WEATHER`).
        weather: u8,
        /// World event (empty when none).
        event: String,
        /// When it ends (Unix ms).
        event_until_ms: u64,
        /// Hoods whose boss is down (`hx.hy`).
        hoods_down: Vec<String>,
    },
    /// The city, pushed by its cell (or re-read).
    #[game_event(id = 6)]
    City {
        /// Bosses down across the city.
        bosses_down: u32,
        /// The city's banner.
        banner: String,
    },
    // ---- from the rooms next door (zone messages, `cross`) ----
    /// The rest of a laser shot that left the sending room through the side
    /// it shares with this one (sent on behalf of the shooter).
    #[game_event(id = 7)]
    LaserLeg {
        /// Room in which the shooter fired (also after a second crossing).
        source: String,
        /// The shooter's shot id.
        shot: u16,
        /// The shooter's name (display only).
        by: String,
        /// Active animal at the shooter's edge. Zero when travelling alone.
        companion: u8,
        /// Where it crosses the shared side (this room's coordinates).
        x: f32,
        /// Where it crosses.
        y: f32,
        /// Where it crosses (height).
        z: f32,
        /// Direction (unit).
        dx: f32,
        /// Direction.
        dy: f32,
        /// Direction.
        dz: f32,
        /// Path left (m).
        dist: f32,
        /// Bounces left.
        bounces: u8,
        /// How long before the shot the shooter's view was (ms): the same
        /// lag compensation here.
        age_ms: u16,
    },
    /// A mob following a player across: this room holds it as a visitor
    /// on a lease ([`PitMessage::MobLease`]) while its home room keeps its
    /// slot away.
    #[game_event(id = 8)]
    MobArrive {
        /// The crossing (unique to the home room's activation).
        transfer: u64,
        /// Its id in its home room.
        home_id: u32,
        /// Its life in its home room (kill facts are keyed by it).
        generation: u32,
        /// Tier.
        tier: u8,
        /// Hit points.
        hp: u32,
        /// Where it comes in (this room's coordinates).
        x: f32,
        /// Where it comes in.
        y: f32,
        /// The principal it chases (a player crossing at the same time).
        chase: String,
    },
    /// Visitor → home room, every second: "still here".
    #[game_event(id = 9)]
    MobBeat {
        /// The crossing.
        transfer: u64,
    },
    /// Home room → visitor's room: the lease goes on.
    #[game_event(id = 10)]
    MobLease {
        /// The crossing.
        transfer: u64,
    },
    /// Either way: the crossing is over (unknown, refused or taken back);
    /// a visitor holding it is dropped, an away slot comes back.
    #[game_event(id = 11)]
    MobRecall {
        /// The crossing.
        transfer: u64,
    },
    /// Visitor → home room: it gave up and walked back to where it came in.
    #[game_event(id = 12)]
    MobHome {
        /// The crossing.
        transfer: u64,
        /// Hit points left.
        hp: u32,
    },
    /// Visitor → home room: it was killed there (the kill fact was emitted
    /// there, keyed by its home identity).
    #[game_event(id = 13)]
    MobFell {
        /// The crossing.
        transfer: u64,
    },
}

/// Mob Pit's client surface (also used by the leaderboard page).
pub fn game_surface() -> GameSurface {
    GameSurface::for_zone::<MobPit>("mobpit")
        .events::<PitEvent>()
        .predict::<PitStep>()
        .pure::<PitRoomFn>()
        .pure::<FieldGuideFn>()
        .pure::<city::CityDirectoryFn>()
        .pure::<StormChartFn>()
        .pure::<rooms::living::DryFuelFn>()
        .pure::<RoomsInReachFn>()
        .pure::<LaserPathFn>()
        .pure::<TellPiecesFn>()
        .pure::<WaysOutFn>()
        .pure::<rooms::earth::TellEarthFn>()
        .pure::<rooms::earth::TellPoolsFn>()
        .pure::<rooms::earth::SurveyEarthFn>()
        .pure::<rooms::earth::camera::TunnelViewFn>()
        .pure::<rooms::MarkerPatchFn>()
        .pure::<RoomTerrainFn>()
        .pure::<FloorPatchFn>()
        .constant("pit_rules", &pit_rules())
        .constant("weather", &WEATHER.map(String::from).to_vec())
        .constant(
            "patterns",
            &game_sim::mobpit::PATTERNS.map(String::from).to_vec(),
        )
        .constant("pit_world", &pit_world())
        .constant("airfield_zone", &room_zone(flight::ROOM))
        .constant("content_packs", &content_packs())
        .constant("gate_room", &GATE_ROOM.to_string())
        .constant(
            "run_phases",
            &game_sim::mobpit::encounter::PHASES
                .map(String::from)
                .to_vec(),
        )
        .constant("arena", &arena_rules())
}

/// Input bit: attack (bit 0 is the Arena's dash).
pub const BUTTON_ATTACK: u16 = PitInput::ATTACK;
/// Melee reach (m, from the player's centre to the mob's edge).
pub const ATTACK_RANGE: f32 = 2.2;
/// Cosine of the half cone angle (60°).
pub const ATTACK_ARC_COS: f32 = 0.5;
/// Damage of the first swing in a chain.
pub const ATTACK_DAMAGE: i32 = 10;
/// Swing cooldown (ticks).
pub const SWING_COOLDOWN: u8 = 13;
/// Swing animation length (ticks).
const SWING_FRAMES: u8 = 6;
/// Player max HP.
pub const PLAYER_HP: i32 = 100;
/// Inputs a player may bank (one per tick).
const MAX_CREDITS: u32 = 4;
/// Three seconds of input at 30 Hz, shared by the room and the predictor.
pub(crate) const INPUT_CAPACITY: u8 = 90;
/// Bound the work for one player after a stall or a slow doorway transfer.
const MAX_INPUTS_PER_ADVANCE: u32 = 8;
/// Interest radius (m): mobs and players farther away are not replicated
/// (the page draws it as the interest ring). From any spawn point every mob
/// home is inside it; walk to a corner and the far side drops out.
pub const VIEW_RADIUS: f32 = 24.0;
/// What a watcher sees (from the room's centre: the whole room). On celld a
/// watcher is passive: it never keeps the room awake.
pub const WATCH_RADIUS: f32 = 30.0;
const AGGRO: f32 = 7.0;
const LEASH: f32 = 15.0;
const WINDUP_TICKS: u16 = 24;
const RECOVER_TICKS: u16 = 18;
const RESPAWN_TICKS: u64 = 120;
/// A player at least this high (m) over the ground jumps over a mob's slam.
pub const SLAM_CLEARANCE: f32 = 0.9;
/// Feet this far down a hole (m): the player fell to its death.
pub const FALL_DEATH: f32 = -2.0;
/// Laser reach (m): the whole path, bounces included.
pub const RANGE: f32 = LASER_RANGE;
/// Most bounces of a laser shot (off walls, obstacles, the floor).
pub const BOUNCES: usize = LASER_BOUNCES;
/// Damage per laser hit.
pub const RANGED_DAMAGE: i32 = 12;
/// Ticks between shots.
pub const FIRE_COOLDOWN: u8 = 12;
/// The same after a demolition charge.
pub const BOMB_COOLDOWN: u8 = 150;
/// Shot animation frames.
const SHOT_FRAMES: u8 = 6;
/// Eye height above the feet (m): where first-person shots leave from.
pub const EYE_HEIGHT: f32 = game_sim::mobpit::ruin::EYES;
/// Where third-person (and top-down) shots leave from, flying level (m).
pub const HIP_HEIGHT: f32 = 0.6;
/// Furthest a shot is rewound (ms): the anti-cheat clamp.
pub const MAX_REWIND_MS: u64 = 600;
/// The body of a player for what falls on it: its radius and height (m).
const PLAYER_BREADTH: f32 = 0.28;
const PLAYER_HEIGHT: f32 = 1.8;
/// Mob body height by tier (m): their hit capsule.
fn mob_height(tier: u8) -> f32 {
    match tier {
        4 => 2.8,
        3 => 2.0,
        2 => 1.5,
        _ => 0.9,
    }
}
const PLAYER_RESPAWN_TICKS: u64 = 90;

/// One content pack: what a content version changes in the rooms (mob
/// pace and toughness) and how clients running it draw them (the tint).
/// The live version comes from the world's content rollout
/// (`distributed_game::world::content_rollout`); the generated
/// `CONTENT_PACKS` gives the pages the same table.
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct ContentPack {
    /// Content version (`""`: the built-in pack).
    pub version: String,
    /// Display name.
    pub name: String,
    /// Mob speed multiplier.
    pub mob_pace: f32,
    /// Mob hit points, percent of the base.
    pub mob_hp_pct: u16,
    /// Mob tint (0xRRGGBB, 0: none).
    pub tint: u32,
    /// Default change notes.
    pub notes: String,
}

/// Every content pack, the built-in one first.
pub fn content_packs() -> Vec<ContentPack> {
    let pack = |version: &str, name: &str, mob_pace, mob_hp_pct, tint, notes: &str| ContentPack {
        version: version.into(),
        name: name.into(),
        mob_pace,
        mob_hp_pct,
        tint,
        notes: notes.into(),
    };
    vec![
        pack("", "Classic", 1.0, 100, 0, ""),
        pack(
            "frostfall",
            "Frostfall",
            0.7,
            120,
            0x8fd3ff,
            "Frostfall: the mobs are frozen stiff (30 % slower) but tougher (+20 % HP).",
        ),
        pack(
            "emberfall",
            "Emberfall",
            1.25,
            85,
            0xff7a3a,
            "Emberfall: the mobs burn hot (25 % faster) and brittle (-15 % HP).",
        ),
    ]
}

/// The pack of `version` (unknown versions run the built-in pack).
pub fn content_pack(version: &str) -> ContentPack {
    let packs = content_packs();
    packs
        .iter()
        .find(|p| p.version == version)
        .cloned()
        .unwrap_or_else(|| packs[0].clone())
}

/// The gate room: stale clients reload when they walk into it.
pub const GATE_ROOM: &str = "pit.0.0";

/// Mob tier stats: (max hp, speed m/s, damage, radius, telegraph radius).
fn tier_stats(tier: u8) -> (i32, f32, i32, f32, f32) {
    match tier {
        4 => (400, 2.2, 22, 1.2, 3.2),
        3 => (100, 3.3, 24, 0.8, 2.6),
        2 => (60, 2.4, 16, 0.7, 2.2),
        _ => (30, 3.0, 9, 0.5, 1.8),
    }
}

/// Mob tiers (1..=3, and 4: a hood's boss).
pub const TIERS: [u8; 4] = [1, 2, 3, BOSS_TIER];
/// A fallen boss stays down at least this long here (its hood's schedule
/// brings it back; the hood's state is read every few seconds).
const BOSS_RESPAWN_TICKS: u64 = 30 * mobpit_tiers::BOSS_RESPAWN_MS / 1000;

/// Hit points of a mob of `tier` in a room of hood tier `difficulty`
/// (each boss kill in the hood makes its rooms 25 % tougher, up to
/// `mobpit_tiers::MAX_TIER`).
fn max_hp(tier: u8, difficulty: u32) -> i32 {
    let d = difficulty.min(mobpit_tiers::MAX_TIER) as i32;
    tier_stats(tier).0 * (4 + d) / 4
}

/// [`max_hp`] under a content pack.
fn pack_hp(tier: u8, difficulty: u32, pack: &ContentPack) -> i32 {
    (max_hp(tier, difficulty) * i32::from(pack.mob_hp_pct) / 100).max(1)
}

/// Damage of a mob of `tier` at hood tier `difficulty` (+20 % per tier).
fn damage(tier: u8, difficulty: u32) -> i32 {
    scale_damage(tier_stats(tier).2, difficulty)
}

fn scale_damage(base: i32, difficulty: u32) -> i32 {
    let d = difficulty.min(mobpit_tiers::MAX_TIER) as i32;
    base * (5 + d) / 5
}
/// Names of the `mob` kind's `state` values, by value.
pub const MOB_STATES: [&str; 6] = ["idle", "chase", "windup", "recover", "return", "dead"];

/// What the page draws of a mob tier (from [`tier_stats`]).
#[derive(Debug, Clone, Copy, PartialEq, GameRecord)]
pub struct MobTier {
    /// Tier (the `mob` kind's `tier`).
    pub tier: u8,
    /// Body radius (m).
    pub radius: f32,
    /// Telegraph radius (m).
    pub tele: f32,
}

/// Mob Pit rules the client draws with (generated `PIT_RULES`).
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct PitRules {
    /// Number of unacknowledged inputs that fit in a room.
    pub input_capacity: u8,
    /// Baseline pet skills and both training paths.
    pub companions: CompanionRules,
    /// Every tier.
    pub tiers: Vec<MobTier>,
    /// `state` names by value.
    pub states: Vec<String>,
    /// Melee reach (m, from the player's centre to the mob's edge).
    pub attack_range: f32,
    /// Half angle of the swing cone (radians).
    pub attack_half_angle: f32,
    /// Swing animation length (ticks; the player's `swing` counts down from it).
    pub swing_frames: u8,
    /// Laser reach (m, the whole path).
    pub range: f32,
    /// Most bounces of a laser shot.
    pub bounces: u8,
    /// Ticks between shots.
    pub fire_cooldown: u8,
    /// Ticks after a demolition charge.
    pub bomb_cooldown: u8,
    /// Eye height above the feet (m): first-person shots.
    pub eye_height: f32,
    /// Hip height (m): level third-person shots.
    pub hip_height: f32,
    /// Furthest a shot is rewound (ms).
    pub max_rewind_ms: u32,
    /// Mob body height by tier (index = tier).
    pub mob_heights: Vec<f32>,
}

/// Ground height under `(x, y)`: the terrain or a stepping stone; 0
/// over a hole (the fall is the player's step's business).
fn floor_at(ground: &Colliders, x: f32, y: f32) -> f32 {
    standing_floor(ground, [x, y], None).unwrap_or(0.)
}

// Older snapshots only distinguished the top from the bed. Keep the
// actual foot height in a gallery or in a house so a middle deck survives hibernation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum SavedFloor {
    Height(f32),
    Legacy(bool),
}

fn standing_floor(
    ground: &Colliders,
    at: [f32; 2],
    underground: Option<SavedFloor>,
) -> Option<f32> {
    let mask = match underground {
        Some(SavedFloor::Height(z)) => return stand(ground, at, z, rooms::STONE_STEP),
        Some(SavedFloor::Legacy(true)) => GROUND_MASK,
        _ => GROUND_MASK | rooms::LAYER_SOIL,
    };
    ground.ground_at(at, mask).map(|g| g.height)
}

fn floor_from(ground: &Colliders, point: [f32; 2], feet: f32) -> f32 {
    rooms::floor_from(ground, point, feet).unwrap_or(0.)
}

/// What feet stand on: the ground, or a stone or a board up to one step above them.
fn stand(ground: &Colliders, at: [f32; 2], feet: f32, step: f32) -> Option<f32> {
    let stone = ground.ground_below(at, feet + step, rooms::STREET_SOLIDS);
    let floor = rooms::floor_from(ground, at, feet)?;
    Some(stone.map_or(floor, |stone| floor.max(stone.height)))
}

fn mob_floor(ground: &Colliders, at: [f32; 2], feet: f32) -> f32 {
    stand(ground, at, feet, rooms::MOB_STEP).unwrap_or(0.)
}

/// Whether a wall is between two places.
fn walled(ground: &Colliders, from: [f32; 3], to: [f32; 3]) -> bool {
    let way: [f32; 3] = std::array::from_fn(|k| to[k] - from[k]);
    let far = way[0].hypot(way[1]).hypot(way[2]);
    far > 0.01
        && ground
            .raycast(&Ray::new(from, way, far).mask(rooms::STREET_SOLIDS))
            .is_some()
}

/// What a page needs to draw an arena (generated `ARENA`).
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct ArenaRules {
    /// Waves in a run.
    pub waves: u8,
    /// Where the rune lies, room-local.
    pub rune_x: f32,
    pub rune_y: f32,
    /// Standing this near the rune starts a run or readies the next wave.
    pub rune_radius: f32,
    /// Walking this near a drop picks it up.
    pub pickup_radius: f32,
    /// The nearest arena to the entrance of the default world.
    pub nearest: String,
    /// What can lie on an arena's floor, in the order a drop, a pickup and
    /// the wardrobe's `owned` mask name it.
    pub items: Vec<ArenaItem>,
}

/// One thing a wave can drop: a choice of a wardrobe slot.
#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct ArenaItem {
    /// The wardrobe slot's key.
    pub slot: String,
    /// The choice of that slot.
    pub choice: u8,
    /// 0 common · 1 uncommon · 2 rare · 3 epic.
    pub rarity: u8,
}

/// The `ARENA` constant.
pub fn arena_rules() -> ArenaRules {
    use game_sim::mobpit::encounter as rules;
    ArenaRules {
        waves: rules::WAVES,
        rune_x: rules::RUNE.0,
        rune_y: rules::RUNE.1,
        rune_radius: rules::RUNE_RADIUS,
        pickup_radius: rules::PICKUP_RADIUS,
        nearest: game_sim::mobpit::room_zone(rules::NEAREST),
        items: (0u8..)
            .zip(game_sim::vesper::ITEMS)
            .map(|(item, (slot, choice))| ArenaItem {
                slot: slot.key.into(),
                choice: *choice as u8,
                rarity: encounter::rarity(item),
            })
            .collect(),
    }
}

/// The `PIT_RULES` constant.
pub fn pit_rules() -> PitRules {
    PitRules {
        input_capacity: INPUT_CAPACITY,
        companions: companion::rules(),
        tiers: TIERS
            .iter()
            .map(|&tier| {
                let (_, _, _, radius, tele) = tier_stats(tier);
                MobTier { tier, radius, tele }
            })
            .collect(),
        states: MOB_STATES.map(String::from).to_vec(),
        attack_range: ATTACK_RANGE,
        attack_half_angle: ATTACK_ARC_COS.acos(),
        swing_frames: SWING_FRAMES,
        range: RANGE,
        bounces: BOUNCES as u8,
        fire_cooldown: FIRE_COOLDOWN,
        bomb_cooldown: BOMB_COOLDOWN,
        eye_height: EYE_HEIGHT,
        hip_height: HIP_HEIGHT,
        max_rewind_ms: MAX_REWIND_MS as u32,
        mob_heights: (0..=4).map(mob_height).collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum MobState {
    Idle = 0,
    Chase = 1,
    Windup = 2,
    Recover = 3,
    Return = 4,
    Dead = 5,
}

struct Mob {
    id: EntityId,
    tier: u8,
    home: (f32, f32),
    x: f32,
    y: f32,
    support: rooms::living::MobSupport,
    contact: Option<landscape::MobContact>,
    face: f32,
    hp: i32,
    state: MobState,
    timer: u16,
    target: Option<PlayerId>,
    generation: u32,
    respawn_at: u64,
    wander: (f32, f32),
    /// The hood tier its hit points are scaled to (for the HP bar).
    difficulty: u32,
    /// The content pack's hit points (percent, for the HP bar).
    hp_pct: u16,
    /// A guest slot (beyond the room's own mobs): holds visitors only.
    guest: bool,
    /// Visiting from another room ([`cross`]).
    visit: Option<cross::Visit>,
    /// This room's mob, away in another room ([`cross`]): hidden here.
    away: Option<cross::Away>,
    /// Following a player who left through a side ([`cross`]).
    follow: Option<cross::Follow>,
    way: detour::Way,
    /// How fast a blast still carries it (m/s).
    thrown: [f32; 2],
}

impl Mob {
    fn refresh_support(&mut self, landscape: &landscape::Landscape, ground: &Colliders) {
        let (at, feet) = ([self.x, self.y], self.support.z);
        self.support = landscape.mob_support_from(
            at,
            || mob_floor(ground, at, feet),
            mob_height(self.tier),
            &mut self.contact,
        );
    }

    fn settle_horizontal(&mut self, colliders: &Colliders, radius: f32) {
        let [x, y] = colliders.push_out([self.x, self.y], radius, GROUND_MASK & !LAYER_FLOOR);
        let lim = movement::HALF - radius;
        self.x = x.clamp(-lim, lim);
        self.y = y.clamp(-lim, lim);
    }

    fn within_melee_height(&self, feet: f32) -> bool {
        // The sword sweeps across the player's torso, with room for limb
        // animation and the mob's beveled armor. Feet and water support
        // are world elevations, so a strike cannot span a water column.
        feet + 1.45 >= self.support.z - 0.15
            && feet + 0.30 <= self.support.z + mob_height(self.tier) + 0.15
    }

    fn within_slam_height(&self, feet: f32) -> bool {
        rooms::living::within_slam_height(self.support.z, mob_height(self.tier), feet)
    }

    fn centre(&self) -> [f32; 3] {
        [self.x, self.y, self.support.z + mob_height(self.tier) * 0.5]
    }

    /// A blast throws it, and it needs a moment to come to. A larger one goes less
    /// far, and a boss stands.
    fn throw(&mut self, way: [f32; 3], speed: f32) {
        if self.state != MobState::Dead && self.tier != BOSS_TIER {
            self.thrown = [way[0], way[1]].map(|v| v * speed / f32::from(self.tier));
            self.state = MobState::Recover;
            self.timer = melee::STAGGER_TICKS;
        }
    }
}

/// The previous doorway record is still accepted from in-flight tickets.
#[derive(GameRecord)]
struct Doorway {
    state: transfer::Motion,
    credits: InputCreditState,
}

/// Server-owned player state carried alongside motion and input credits.
/// Timers are remaining room ticks, so the receiving room continues them.
#[derive(Clone, Copy, GameRecord)]
struct PlayerCombat {
    hp: i32,
    face: f32,
    swing_cd: u8,
    swing_anim: u8,
    level: u32,
    regen: u8,
    fire_cd: u8,
    shot_anim: u8,
}

impl PlayerCombat {
    fn fresh(hp: i32, face: f32) -> Self {
        Self {
            hp,
            face,
            swing_cd: 0,
            swing_anim: 0,
            level: 1,
            regen: 0,
            fire_cd: 0,
            shot_anim: 0,
        }
    }

    fn carried(player: &Player) -> Self {
        Self {
            hp: player.hp,
            face: player.face,
            swing_cd: player.swing_cd,
            swing_anim: player.swing_anim,
            level: player.level,
            regen: player.regen,
            fire_cd: player.fire_cd,
            shot_anim: player.shot_anim,
        }
    }

    fn validated(self) -> Self {
        Self {
            // Only living players can depart. The signed transfer owns their HP.
            hp: self.hp.clamp(1, PLAYER_HP),
            face: if self.face.is_finite() {
                self.face
            } else {
                0.0
            },
            swing_cd: self.swing_cd.min(SWING_COOLDOWN),
            swing_anim: self.swing_anim.min(SWING_FRAMES),
            level: self.level.max(1),
            fire_cd: self.fire_cd.min(BOMB_COOLDOWN),
            shot_anim: self.shot_anim.min(SHOT_FRAMES),
            ..self
        }
    }
}

#[derive(GameRecord)]
struct PlayerHandoff {
    doorway: Doorway,
    combat: PlayerCombat,
    approach: Approach,
}

#[derive(GameRecord)]
struct SeamHandoff {
    player: PlayerHandoff,
    fractures: Vec<crate::seams::Fracture>,
}

/// Append the active melee clocks after the entire seam ticket to keep
/// older in-flight records unambiguous during a room upgrade.
#[derive(GameRecord)]
struct MeleeHandoff {
    seam: SeamHandoff,
    melee: melee::Melee,
}

#[derive(GameRecord)]
struct CharacterHandoff {
    fight: MeleeHandoff,
    wardrobe: wardrobe::Ticket,
}

#[derive(GameRecord)]
struct ConditionHandoff {
    actor: CharacterHandoff,
    condition: condition::Ticket,
}

/// Preserve existing tickets verbatim for undamaged vehicles and walkers.
#[derive(GameRecord)]
struct VehicleHandoff {
    fight: MeleeHandoff,
    dents: u32,
    wardrobe: Option<wardrobe::Ticket>,
    condition: condition::Ticket,
}

#[derive(GameRecord)]
struct ArmedHandoff {
    actor: seating::Handoff,
    hands: arms::Hands,
}

// Only the latest ticket has a pose. Keep every earlier prefix intact.
#[derive(GameRecord)]
struct PetHandoff {
    actor: ArmedHandoff,
    training: Option<training::Ticket>,
    formation: Option<companion::Formation>,
}

#[derive(GameRecord)]
struct PassageHandoff {
    actor: PetHandoff,
    soil: crate::seams::PassageSoil,
}

/// Only the player can request quiet exploration. An accepted attack
/// overrides it for five seconds, even across a room change.
const ALERT_TICKS: u8 = 150;

#[derive(Clone, Copy, Default, GameRecord)]
struct Approach {
    exploring: bool,
    alert: u8,
}

impl Approach {
    fn step(&mut self) {
        self.alert = self.alert.saturating_sub(1);
    }
    fn provoke(&mut self) {
        self.alert = ALERT_TICKS;
    }
    fn attracts(self) -> bool {
        !self.exploring || self.alert > 0
    }
}

struct Player {
    id: EntityId,
    principal: String,
    name: String,
    state: MoveState,
    pilot: flight::Pilot,
    hp: i32,
    face: f32,
    swing_cd: u8,
    swing_anim: u8,
    pull: Option<(u16, u64)>,
    /// Residents riding with this driver. Kept out of predicted movement.
    locals: u8,
    melee: melee::Melee,
    wardrobe: wardrobe::Wardrobe,
    pet: companion::Companion,
    hands: arms::Hands,
    // Local to this visit. A yard choice never follows a doorway.
    match_kit: arms::Loadout,
    stride: arms::Stride,
    condition: condition::Condition,
    dead_until: Option<u64>,
    level: u32,
    regen: u8,
    /// Ranged cooldown (ticks) and bow animation frames.
    fire_cd: u8,
    shot_anim: u8,
    approach: Approach,
    steps: footsteps::Footsteps,
    /// Whether it has moved since it came in. Before that it may still wait for the
    /// first picture, and the ice below it waits too.
    moved: bool,
    /// Handed to a neighbouring room: no more steps here.
    leaving: bool,
    /// Told it must reload at the entrance (it runs older content).
    told_stale: bool,
    /// Passenger admission can precede the independent driver handoff.
    waiting_for_driver: Option<u64>,
}

impl Player {
    fn companion_credit(&self) -> u8 {
        if self.dead_until.is_some() || self.state.drive != 0 {
            0
        } else {
            self.pet.bond.kind()
        }
    }

    /// A blow comes from `source`, seen from them. What their guard and
    /// steel let through of it.
    fn defend(&mut self, source: [f32; 2], damage: i32) -> melee::Contact {
        let mut contact = self.melee.defend(self.face, source, damage);
        contact.damage = self
            .wardrobe
            .kit()
            .received(contact.damage, contact.blocked);
        contact
    }
}

struct PendingKill {
    principal: VerifiedPrincipal,
    reply: Option<String>,
    x: f32,
    y: f32,
    emitted: Duration,
}

/// Which room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomConfig {
    /// Room coordinates.
    pub room: (i32, i32),
    /// World seed.
    pub seed: u32,
}

impl RoomConfig {
    /// The room of zone `pit.<x>.<y>` in world `seed`.
    pub fn for_zone(zone_id: &str, seed: u32) -> Option<Self> {
        parse_room(zone_id).map(|room| Self { room, seed })
    }
}

/// What a room keeps while it hibernates (and in every periodic persist).
#[derive(Debug, Default, Serialize, Deserialize)]
struct Snapshot {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stands: Vec<airfield::AircraftView>,
    #[serde(default)]
    landscape: landscape::Saved,
    kills: u32,
    mobs: Vec<SavedMob>,
    /// Where each player last stood, by verified principal: the parked
    /// players and, at the time of the snapshot, the connected ones (so a
    /// node crash keeps the last persisted position).
    #[serde(default)]
    parked: Vec<Parked>,
    #[serde(default)]
    ruin: Option<ruin::SavedRuin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    earth: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pools: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    water_edges: Vec<[u64; 4]>,
    /// Millimetres held behind a full tunnel ceiling, keyed by terrain post.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    water_pressure: Vec<[u16; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    city_damage: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parking: Vec<u8>,
    /// Legacy city snapshots predate taxi service. Only add a route once,
    /// even if a player later drives the taxi out of the block.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    taxi_seeded: bool,
    /// An arena's run and what lies on its floor.
    #[serde(default)]
    encounter: Option<encounter::Saved>,
}

/// A player's place in a room after its slot ended (closed the page, grace
/// expired, room restarted): a fresh join of the same principal resumes
/// there instead of at a spawn point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Parked {
    principal: String,
    x: f32,
    y: f32,
    face: f32,
    hp: i32,
    /// Earlier saves have a single exposed surface at each position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    underground: Option<SavedFloor>,
}

/// Most players a room remembers (oldest forgotten first).
const MAX_PARKED: usize = 256;

#[derive(Debug, Serialize, Deserialize)]
struct SavedMob {
    id: u32,
    x: f32,
    y: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    underground: Option<SavedFloor>,
    face: f32,
    hp: i32,
    dead: bool,
    generation: u32,
    /// Ticks until a dead mob respawns.
    respawn_in: u64,
    /// Away in another room: `(room, crossing)` ([`cross`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    away: Option<(String, u64)>,
}

/// The Mob Pit room zone.
pub struct MobPit {
    fleet: Option<airfield::Fleet>,
    landscape: landscape::Landscape,
    room: RoomConfig,
    players: BTreeMap<PlayerId, Player>,
    credits: InputCredits,
    mobs: Vec<Mob>,
    pillars: Vec<Pillar>,
    /// Kills emitted and not settled yet (some may still wait in the
    /// host's fact backlog).
    pending: HashMap<String, PendingKill>,
    /// Facts waiting in the host's backlog at the last tick (the HUD).
    facts_queued: usize,
    last_tick: Option<Duration>,
    tick_ms: f32,
    tick_max_ms: f32,
    tick_max_window: f32,
    window_ticks: u32,
    committed: u32,
    kills: u32,
    restored: bool,
    /// The last tick run (hibernation stores timers relative to it).
    tick: u64,
    /// Players whose slot ended here, oldest first (see [`Parked`]).
    parked: Vec<Parked>,
    /// The tiers above the room (from their cells).
    world: WorldTiers,
    /// This activation told its borough it is awake (arms its events).
    awake_reported: bool,
    /// Ranged shots of this tick, resolved after the players stepped.
    fires: Vec<Fire>,
    ordnance: arms::Ordnance,
    practice: arms::Practice,
    fights: fight::Fights,
    /// The content pack of the room's content version.
    pack: ContentPack,
    /// Seeded ground, obstacles and open sides for this activation.
    movement: RoomMovement,
    /// Cached between impacts for the global view and snapshots.
    earth: Vec<u8>,
    runoff: rooms::earth::Runoff,
    /// The room's old wall, if it has one.
    ruin: Option<ruin::Ruin>,
    camps: camp::Camps,
    buildings: Vec<city::Building>,
    city_damage: city::Damage,
    city_changed: bool,
    /// Whether something of the walls around it may have changed since the next rooms
    /// were told, and how much of each side was gone then.
    walls_changed: bool,
    walls_told: [u32; 4],
    street: traffic::Street,
    /// Players who just left through a side, for mobs to follow ([`cross`]).
    departed: Vec<cross::Departed>,
    /// Crossings started by this activation.
    transfers: TransferIds,
    /// The run of an arena room and what it dropped ([`encounter`]).
    encounter: encounter::Encounter,
}

/// Who killed a mob: a player in this room, or a shooter next door whose
/// laser came through (its principal verified there).
#[derive(Clone, Debug)]
enum Killer {
    Here(PlayerId),
    Next {
        principal: VerifiedPrincipal,
        source: String,
        name: String,
        companion: u8,
    },
    /// A stone that fell for no one's doing.
    Nobody,
}

/// A melee swing with the position at the exact consumed command.
struct Swing {
    player: PlayerId,
    timing: Option<ShotTiming>,
    strike: Strike,
    damage: i32,
}

/// A ranged shot to resolve.
struct Fire {
    player: PlayerId,
    shot: u16,
    client_tick: u32,
    delay_ms: u16,
    origin: [f32; 3],
    dir: [f32; 3],
    compensated: bool,
}

fn spawn_state(player: PlayerId, ground: &Colliders, room: (i32, i32)) -> MoveState {
    if let Some([x, y, z]) = rooms::arms::yard::spawn(room) {
        return MoveState {
            x,
            y,
            z,
            ..MoveState::default()
        };
    }
    const SPOTS: [(f32, f32); 6] = [
        (-4.5, -4.5),
        (4.5, -4.5),
        (4.5, 4.5),
        (-4.5, 4.5),
        (0.0, -5.5),
        (0.0, 5.5),
    ];
    // A taxi can be waiting on the usual arrival spot, or somebody has built there. Try
    // the other established entrances in order, and places further out, before falling
    // back to that spot.
    let first = player.0 as usize % SPOTS.len();
    let at = |(x, y)| MoveState {
        x,
        y,
        z: floor_at(ground, x, y),
        ..MoveState::default()
    };
    let clear = SPOTS
        .iter()
        .cycle()
        .skip(first)
        .take(SPOTS.len())
        .copied()
        .chain((0..48).map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / 16.).sin_cos();
            let far = 9. + 3. * (i / 16) as f32;
            (far * c, far * s)
        }))
        .map(at)
        .find(|s| {
            !ground.overlaps(
                [s.x, s.y],
                0.37,
                [s.z + 0.08, s.z + 1.78],
                rooms::LAYER_PARKED | LAYER_PIECE,
            )
        });
    rooms::canonicalize(clear.unwrap_or_else(|| at(SPOTS[first])))
}

fn step_toward(x: &mut f32, y: &mut f32, tx: f32, ty: f32, stride: f32) -> f32 {
    let (dx, dy) = (tx - *x, ty - *y);
    let d = (dx * dx + dy * dy).sqrt();
    if d > 1e-4 {
        let s = stride.min(d);
        *x += dx / d * s;
        *y += dy / d * s;
    }
    dy.atan2(dx)
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

impl MobPit {
    /// The room this zone is.
    pub fn room(&self) -> RoomConfig {
        self.room
    }

    fn profile_event(xp: u64, level: u32, kills: u32, source: &str) -> PitEvent {
        PitEvent::Profile(Profile {
            xp,
            level,
            kills,
            level_xp: level_floor(level),
            next_level_xp: level_floor(level + 1),
            source: source.into(),
        })
    }

    fn player_by_principal(&self, principal: &str) -> Option<PlayerId> {
        self.players
            .iter()
            .find(|(_, p)| p.principal == principal)
            .map(|(id, _)| *id)
    }

    /// The height of feet that do not stand on the ground there, but above or below it.
    fn off_ground(&self, x: f32, y: f32, z: f32) -> Option<SavedFloor> {
        let ground = standing_floor(self.movement.ground(), [x, y], None);
        let on_it = ground.is_some_and(|ground| (ground - z).abs() < 0.05);
        (!on_it).then_some(SavedFloor::Height(z))
    }

    /// Where `player` stands now, unless it is dead or handed off.
    fn parked_of(&self, player: &Player) -> Option<Parked> {
        (player.dead_until.is_none()
            && !player.leaving
            && !player.principal.is_empty()
            && player.pilot.slot == 0)
            .then(|| Parked {
                principal: player.principal.clone(),
                x: player.state.x,
                y: player.state.y,
                underground: self.off_ground(player.state.x, player.state.y, player.state.z),
                face: player.face,
                hp: player.hp,
            })
    }

    /// Remember `parked` (replacing the principal's older entry).
    fn park(&mut self, parked: Parked) {
        self.parked.retain(|p| p.principal != parked.principal);
        if self.parked.len() >= MAX_PARKED {
            self.parked.remove(0);
        }
        self.parked.push(parked);
    }

    /// Take `principal`'s parked place, if it is still a place a player can
    /// stand (never trusted blindly: snapshots outlive code changes).
    fn unpark(&mut self, principal: &str) -> Option<(MoveState, i32, f32)> {
        let index = self.parked.iter().position(|p| p.principal == principal)?;
        let parked = self.parked.remove(index);
        if let Some(fleet) = &self.fleet {
            let state = fleet.resume(self.room.seed, &parked)?;
            return parked.face.is_finite().then_some((
                state,
                parked.hp.clamp(1, PLAYER_HP),
                parked.face,
            ));
        }
        let state = MoveState {
            x: parked.x,
            y: parked.y,
            z: standing_floor(
                self.movement.ground(),
                [parked.x, parked.y],
                parked.underground,
            )?,
            ..MoveState::default()
        };
        (admissible_with_open(&state, self.movement.open()) && parked.face.is_finite()).then(|| {
            (
                rooms::canonicalize(state),
                parked.hp.clamp(1, PLAYER_HP),
                parked.face,
            )
        })
    }

    fn emit_kill(&mut self, ctx: &mut Ctx<'_, Self>, killer: Killer, mob: usize) {
        let m = &self.mobs[mob];
        let (x, y, tier, id) = (m.x, m.y, m.tier, m.id.get());
        // What died, by its home identity: a visitor's kill is keyed by its
        // home room's id and life, so it settles once whichever room saw it.
        let (home, home_id, generation) = match &m.visit {
            Some(v) => (v.held.from().to_string(), v.home_id, v.generation),
            None => (ctx.zone_id().to_string(), id, m.generation),
        };
        let (name, killer_id, companion) = match &killer {
            Killer::Here(player) => {
                let Some(p) = self.players.get(player) else {
                    return;
                };
                (p.name.clone(), p.id.get(), p.companion_credit())
            }
            Killer::Next {
                name, companion, ..
            } => (name.clone(), 0, *companion),
            Killer::Nobody => return,
        };
        self.kills += 1;
        // The cell command's own input: what died, never who or how much XP.
        let input = RecordKillInput {
            mob: format!("{home}/m{home_id}"),
            tier,
            companion: (companion != 0).then_some(companion),
            name: name.clone(),
        };
        let fact = if m.visit.is_some() {
            ctx.fact_with_key(&input, &[&home, &format_args!("m{home_id}"), &generation])
        } else {
            ctx.fact_with_key(&input, &[&format_args!("m{id}"), &generation])
        };
        let Ok(fact) = fact else {
            return;
        };
        let key = fact.key().to_string();
        ctx.broadcast(&PitEvent::Kill {
            key: key.clone(),
            mob: id,
            tier,
            x,
            y,
            killer: killer_id,
            killer_name: name.clone(),
        });
        // Through the host's backlog: never refused for backpressure.
        let (principal, reply) = match killer {
            Killer::Here(player) => {
                let Some(owner) = ctx.verified_principal(player) else {
                    return;
                };
                (owner, None)
            }
            Killer::Next {
                principal, source, ..
            } => (principal, Some(source)),
            Killer::Nobody => return,
        };
        let queued = ctx.queue_fact_as(&principal, fact);
        // Refused only when the killer left first or the room has no sink:
        // nothing durable to wait for.
        if queued.is_ok() {
            let emitted = ctx.now();
            self.pending.insert(
                key,
                PendingKill {
                    principal,
                    reply,
                    x,
                    y,
                    emitted,
                },
            );
        }
        if tier == BOSS_TIER {
            self.boss_fell(ctx, generation, name);
        }
    }

    /// Tell the borough a room of it is awake (a zone fact, once per
    /// activation): its cell arms its world event cycle.
    fn report_awake(&mut self, ctx: &mut Ctx<'_, Self>) {
        let input = mobpit_tiers::RoomAwakeInput {
            borough: pair_shard((self.world.borough_x, self.world.borough_y)),
            room: ctx.zone_id().to_string(),
        };
        let boot = ctx.boot_epoch();
        if let Ok(fact) = ctx.fact_with_key(&input, &[&"awake", &boot]) {
            self.awake_reported = ctx.emit_fact(fact).is_ok();
        }
    }

    /// The effect of the borough's world event right now.
    fn event(&self) -> &str {
        self.world.event.as_str()
    }

    /// The hood's boss fell here: a zone fact into the hood's cell (keyed
    /// by the boss's life; the hood raises its tier and brings the boss
    /// back on its own schedule) and the news to everyone in the room.
    fn boss_fell(&mut self, ctx: &mut Ctx<'_, Self>, generation: u32, by: String) {
        let hood = (self.world.hood_x, self.world.hood_y);
        let input = BossDefeatedInput {
            hood: pair_shard(hood),
            room: ctx.zone_id().to_string(),
            generation,
            by: by.clone(),
        };
        if let Ok(fact) = ctx.fact_with_key(&input, &[&"boss", &generation]) {
            if ctx.emit_fact(fact).is_err() {
                // Backpressure or shutdown: the hood learns of the next fall.
            }
        }
        self.world.boss_down = true;
        self.world.hood_tier += 1;
        self.world.last_by = by.clone();
        ctx.broadcast(&PitEvent::BossDown {
            by,
            hood_tier: self.world.hood_tier,
        });
        ctx.broadcast(&PitEvent::World(self.world.clone()));
    }

    fn interest_radius(&self) -> f32 {
        if self.fleet.is_some() {
            airfield::RADIUS
        } else if self.room.room == rooms::arms::yard::ROOM {
            // Opposite starts are 30 m apart, outside the normal 24 m
            // exploration ring. A duel can span the full room diagonal.
            // Replicate the bodies and their HandsView for every sight line.
            rooms::ROOM_SIZE * std::f32::consts::SQRT_2
        } else {
            VIEW_RADIUS
        }
    }

    fn step_players(&mut self, ctx: &mut Ctx<'_, Self>) -> (Vec<Swing>, Vec<blast::Charge>) {
        let mut charges = Vec::new();
        let tick = ctx.tick();
        let mut swings = Vec::new();
        let mut fires = Vec::new();
        let mut fallen: Vec<PlayerId> = Vec::new();
        let radius = self.interest_radius();
        let blessing = self.world.event == "blessing";
        // InputCredits accounts for dropped ticks. Cooldowns use the same
        // elapsed time so a shot or swing after a stall is still answered.
        let elapsed = u8::try_from(ctx.dropped_ticks().saturating_add(1)).unwrap_or(u8::MAX);
        let mut passes = Vec::new();
        let mut cabins = seating::Cabins::read(&self.players);
        let mut traffic: Vec<_> = self
            .players
            .iter()
            .filter_map(|(id, p)| Vehicle::of(p.state).map(|v| (*id, v)))
            .collect();
        for (id, p) in &mut self.players {
            p.melee.advance(elapsed);
            p.swing_cd = p.swing_cd.saturating_sub(elapsed);
            p.fire_cd = p.fire_cd.saturating_sub(elapsed);
            p.shot_anim = p.shot_anim.saturating_sub(1);
            p.swing_anim = p.swing_anim.saturating_sub(1);
            p.pull = p.pull.filter(|&(_, until)| {
                ctx.tick() < until
                    && !p.leaving
                    && p.dead_until.is_none()
                    && p.state.drive == 0
                    && p.swing_anim == 0
                    && p.state.vx.hypot(p.state.vy) < 1.
            });
            if let Some(until) = p.dead_until {
                // A vehicle survives its driver. Never drop the only copy on respawn.
                if p.state.drive != 0 {
                    self.movement
                        .transfer_vehicle(p.state, MoveState::default(), &mut p.locals);
                    ctx.set_colliders(self.movement.colliders());
                    p.state.drive = 0;
                    p.state.dents = 0;
                    p.state.travel = 0;
                }
                // Dead: inputs are consumed but ignored.
                let _ = ctx.take_inputs(*id, ConsumePolicy::Drain);
                if tick >= until {
                    p.state = spawn_state(*id, self.movement.ground(), self.room.room);
                    p.hp = PLAYER_HP;
                    p.condition.revive(ctx.unix_ms());
                    p.hands = arms::Hands::default();
                    p.dead_until = None;
                    p.approach.alert = 0;
                }
                continue;
            }
            if p.leaving {
                continue;
            }
            p.approach.step();
            while let Some(input) = self.credits.take_next(ctx, *id) {
                // The room may drain multiple funded 30 Hz frames after a
                // stall. Advance weapon timers once for each of those frames,
                // exactly as on the predicting client, never from client time.
                p.hands.advance(1);
                let client_tick = input.client_tick;
                let seq = input.seq;
                let input = input.input;
                if let Some(cmd) = input.fight() {
                    // Sample velocity before stripping the exclusive frame.
                    // A batch may contain several idle frames after the press.
                    self.fights
                        .request(*id, cmd, seq, tick, [p.state.vx, p.state.vy]);
                }
                // Spend the very first ordinary movement frame on the
                // motor once the attacker's follow-through can be cut.
                if self.fights.planted(*id) {
                    let world = input.controls();
                    if world.mx != 0
                        || world.my != 0
                        || world.buttons & (PitInput::DASH | PitInput::JUMP | PitInput::INTERACT)
                            != 0
                    {
                        self.fights.resume(*id, tick);
                    }
                    if self.fights.planted(*id) {
                        continue;
                    }
                }
                if let Some(part) = input.fitting() {
                    p.wardrobe.fit(ctx, *id, part);
                }
                if let Some(fleet) = &mut self.fleet {
                    fleet.command(self.room.seed, p, input.controls());
                    continue;
                }
                if let Some(order) = input.companion() {
                    p.pet.command(ctx, *id, order);
                }
                if input.ready() {
                    self.encounter.ask(*id);
                }
                if let Some(order) = input.order() {
                    self.camps.wish(*id, order, ctx.tick());
                }
                let input = input.controls();
                self.practice.request(*id, p, input);
                // An invalid loadout must not buy a faster movement mode, a
                // bow shot or a melee action before the trigger is checked.
                if self.practice.competing(*id)
                    && !input
                        .firearm()
                        .is_some_and(|cmd| p.match_kit.permits(cmd, input.fire()))
                {
                    continue;
                }
                let input = p.stride.judge(&p.state, input);
                let held = self.practice.holding(*id);
                p.wardrobe.movement(&mut p.state);
                p.approach.exploring = input.buttons & PitInput::EXPLORE != 0;
                // Same step as the Wasm predictor, with the room already prepared.
                let action = input.buttons & PitInput::INTERACT != 0
                    && p.state.travel & rooms::living::USING == 0;
                p.state.ambient = self.landscape.ambient(p.state);
                let before = p.state;
                if !held {
                    let mut collision = None;
                    if before.drive == 0 && input.pull() {
                        if action {
                            cabins.request_pull(*id);
                        }
                        // Only the initial edge can request a pull. Holding this
                        // chord must not board, attack or interact with a crop.
                        p.state = self.movement.step(before, input);
                        continue;
                    }
                    if let Some(seated) = (action && before.drive == 0)
                        .then(|| cabins.board(before, self.movement.parking()))
                        .flatten()
                    {
                        p.state = seated;
                    } else if cabins.waiting(before, &self.street.alighting) {
                        p.state.vx = 0.;
                        p.state.vy = 0.;
                        p.state.drive |= 1 << 29;
                        p.state.buf = 0;
                        p.state.cd = 0;
                    } else if let Some((next, impact)) = (before.drive != 0)
                        .then(|| self.movement.road_step(before, input))
                        .flatten()
                    {
                        p.state = next;
                        collision = impact;
                    } else {
                        p.state = self.movement.step(before, input);
                    }
                    if before.drive != 0 || p.state.drive != 0 {
                        // Other driven vehicles are authoritative, just as other
                        // players are. Test the same footprints as parked traffic.
                        if let Some(v) = Vehicle::of(p.state) {
                            let from = Vehicle::of(before);
                            if let Some(&(other, hull)) = traffic
                                .iter()
                                .find(|(other, hull)| other != id && v.blocked_by(from, *hull))
                            {
                                if let Some(body) = from {
                                    let crash = traffic::bump(body, hull, p.state);
                                    passes
                                        .push(traffic::Pass::collision(*id, other, before, crash));
                                }
                                p.state = rooms::canonicalize(MoveState {
                                    vx: -before.vx * 0.12,
                                    vy: -before.vy * 0.12,
                                    buf: 0,
                                    cd: 0,
                                    ..before
                                });
                            } else if from.is_some() {
                                passes.push(traffic::Pass::moving(*id, before, p.state, collision));
                            }
                        }
                        if self
                            .movement
                            .transfer_vehicle(before, p.state, &mut p.locals)
                        {
                            ctx.set_colliders(self.movement.colliders());
                        }
                        cabins.update(*id, p.state, p.locals);
                        traffic.retain(|(who, _)| who != id);
                        if let Some(v) = Vehicle::of(p.state) {
                            traffic.push((*id, v));
                        }
                        p.face = Drive(if p.state.drive != 0 {
                            p.state.drive
                        } else {
                            before.drive
                        })
                        .yaw();
                        p.melee = melee::Melee::default();
                        p.hands.stow();
                        p.shot_anim = 0;
                        p.swing_anim = 0;
                        // Stop consuming commands on the departing side. A
                        // quick driver can clear the overlap in a few inputs.
                        if self.movement.onward(p.state).is_some() {
                            break;
                        }
                        // Pedals, brakes and steering cannot also fire a weapon,
                        // plant a crop, roll or interact with the landscape.
                        continue;
                    }
                }
                if before.dash == 0
                    && p.state.dash > 0
                    && before.air == 0
                    && before.travel & rooms::living::MODE == rooms::living::FOOT
                {
                    p.condition.roll(ctx.unix_ms(), p.wardrobe.kit());
                }
                p.melee.command(
                    input,
                    before,
                    p.state,
                    p.swing_anim == 0 && p.shot_anim == 0,
                );
                p.moved |= (input.mx, input.my) != (0, 0)
                    || input.buttons & (PitInput::DASH | PitInput::JUMP) != 0;
                let feedback = if p.moved && self.landscape.tread(p.state, input) {
                    self.landscape.publish_fracture(ctx, [p.state.x, p.state.y]);
                    Some("Ice fractured")
                } else if let Some((plot, seed)) = input.sowing() {
                    Some(if p.hp > 0 {
                        self.landscape.sow(p.state, plot, seed)
                    } else {
                        "Stand on the selected plot"
                    })
                } else if action && p.state.travel & rooms::living::MODE == rooms::living::FOOT {
                    self.landscape.action(p.state, &mut p.hp)
                } else {
                    None
                };
                if let Some(message) = feedback {
                    ctx.send(
                        *id,
                        &PitEvent::Activity {
                            message: message.to_owned(),
                        },
                    );
                }
                if let Some(face) = input.facing() {
                    p.face = face;
                }
                if let Some(ruin) = &mut self.ruin {
                    let (sx, sy) = (f32::from(input.mx), f32::from(input.my));
                    let walks = sx.hypot(sy) > 20.0;
                    if walks && p.state.vx.hypot(p.state.vy) < 0.3 {
                        let at = [p.state.x, p.state.y, p.state.z];
                        ruin.shove(ctx.colliders(), at, sy.atan2(sx));
                    }
                }
                self.ordnance
                    .command(ctx, (*id, p), input, client_tick, &self.practice);
                // A rejected firearm input must never become a free bow shot.
                if !held && input.firearm().is_none() && input.fire() && p.fire_cd == 0 {
                    p.fire_cd = if input.bomb() {
                        BOMB_COOLDOWN
                    } else {
                        FIRE_COOLDOWN
                    };
                    p.approach.provoke();
                    p.shot_anim = SHOT_FRAMES;
                    if input.charge() {
                        charges.push(blast::Charge::new(*id, p.state, input));
                    } else {
                        fires.push(Fire {
                            player: *id,
                            shot: input.shot,
                            client_tick,
                            delay_ms: input.delay_ms,
                            // First person: from the eye along the look; else
                            // level, at waist height, along the yaw.
                            origin: [
                                p.state.x,
                                p.state.y,
                                p.state.z + if input.aims() { EYE_HEIGHT } else { HIP_HEIGHT },
                            ],
                            dir: if input.aims() {
                                input.aim_dir()
                            } else {
                                PitInput {
                                    pitch: 0.0,
                                    ..input
                                }
                                .aim_dir()
                            },
                            compensated: input.buttons & PitInput::NO_COMP == 0,
                        });
                    }
                }
                if !held && input.attack() && p.swing_cd == 0 {
                    let timing = input.firearm().map(|cmd| ShotTiming {
                        client_tick,
                        interp_delay: Duration::from_millis(u64::from(cmd.delay_ms)),
                    });
                    p.swing_cd = if timing.is_some() {
                        (rooms::arms::moves::STRIKE_REST_MS * 30).div_ceil(1000) as u8
                    } else {
                        SWING_COOLDOWN
                    };
                    p.approach.provoke();
                    p.swing_anim = SWING_FRAMES;
                    let kit = p.wardrobe.kit();
                    let damage = kit.strike(p.melee.strike());
                    let strike = Strike {
                        at: [p.state.x, p.state.y, p.state.z],
                        face: p.face,
                        pitch: (input.aims() && input.pitch.is_finite()).then_some(input.pitch),
                        cut: p.melee.combo,
                        sword: kit.has(SWORD),
                    };
                    swings.push(Swing {
                        timing,
                        player: *id,
                        strike,
                        damage,
                    });
                }
                // Past a wall line: the neighbour takes the rest.
                if self.movement.onward(p.state).is_some() {
                    break;
                }
            }
            ctx.set_view(*id, View::new(p.state.x, p.state.y, radius));
            if self.fleet.is_some() {
                continue;
            }
            p.regen = p.regen.wrapping_add(1);
            // A blessing (the borough's world event) heals five times as fast.
            let every = if blessing { 3 } else { 15 };
            if p.regen % every == 0 && p.hp < PLAYER_HP && !self.fights.hostile(*id) {
                p.hp += 1;
            }
            if tick.is_multiple_of(15) {
                let (damage, burning, rain) = self.landscape.exposure(p.state);
                p.hp -= damage;
                let mode = p.state.travel & rooms::living::MODE;
                let water = matches!(mode, rooms::living::SWIM | rooms::living::DIVE);
                let active = p.swing_anim != 0 || p.state.vx.hypot(p.state.vy) > 2.3;
                let kit = p.wardrobe.kit();
                p.condition.climate(ctx.unix_ms(), kit, water, rain, active);
                if burning {
                    p.condition.scorch(ctx.unix_ms(), kit);
                } else if damage > 0 {
                    p.condition.roll(ctx.unix_ms(), kit);
                }
            }
            if p.hp <= 0
                || p.state.z <= FALL_DEATH
                    && self
                        .movement
                        .ground()
                        .ground_at([p.state.x, p.state.y], GROUND_MASK)
                        .is_none()
            {
                // A lethal hazard or an unsupported fall below the map.
                p.hp = 0;
                (p.state.vx, p.state.vy) = (0.0, 0.0);
                p.dead_until = Some(tick + PLAYER_RESPAWN_TICKS);
                p.melee = melee::Melee::default();
                fallen.push(*id);
                ctx.send(
                    *id,
                    &PitEvent::Died {
                        respawn_ms: (PLAYER_RESPAWN_TICKS * 1000 / 30) as u32,
                    },
                );
            }
        }
        for m in &mut self.mobs {
            if m.target.is_some_and(|t| fallen.contains(&t)) {
                m.target = None;
            }
        }
        self.step_riders(ctx);
        self.resolve_traffic(ctx, passes);
        cabins.finish(self, ctx);
        self.fires = fires;
        (swings, charges)
    }

    /// Players past a wall line (through a doorway passage) move to the
    /// neighbouring room, at the same world point. A portal takes them to its
    /// other side.
    fn walk_through_doorways(&mut self, ctx: &mut Ctx<'_, Self>) {
        let (rx, ry) = self.room.room;
        let crossing_now: Vec<_> = self
            .players
            .iter()
            .filter(|(_, p)| p.dead_until.is_none() && !p.leaving)
            .filter_map(|(&id, p)| Some((id, self.movement.onward(p.state)?)))
            .collect();
        for (player, (to, state)) in crossing_now {
            let target = room_zone(to);
            // A client on older content (a live update happened) only
            // passes into the entrance, which reloads it.
            let held = ctx.is_stale(player) && target != GATE_ROOM;
            let soil = self.passage_to((to.0 - rx, to.1 - ry));
            let p = self.players.get_mut(&player).expect("player");
            // Carried through the doorway: the player's state in the
            // neighbour's frame (a jump carries on).
            let carried = PlayerHandoff {
                doorway: Doorway {
                    state: state.into(),
                    credits: self.credits.snapshot(player),
                },
                combat: PlayerCombat::carried(p),
                approach: p.approach,
            };
            if held && !p.told_stale {
                p.told_stale = true;
                ctx.send(
                    player,
                    &PitEvent::Stale {
                        gate: GATE_ROOM.into(),
                        version: ctx.content_version().to_string(),
                    },
                );
            }
            let arrived = if !held && parse_room(&target).is_some() {
                let fractures = self.landscape.carried_fractures(to);
                let armed = p.hands != arms::Hands::default();
                let training = p.pet.training.ticket;
                let training = (training != training::Ticket::default()).then_some(training);
                // A portal can lead to another map. Only neighbouring rooms
                // share a stretch of ground on both sides of the boundary.
                let formation =
                    rooms::crossing(p.state.x, p.state.y).and_then(|_| p.pet.formation(p.state));
                let extended = training.is_some() || formation.is_some() || soil.is_some();
                let with_companion = extended || p.pet.bond != companion::Bond::default();
                if armed
                    || with_companion
                    || p.locals != 0
                    || (state.drive != 0 && state.dents != 0)
                {
                    let actor = VehicleHandoff {
                        fight: MeleeHandoff {
                            seam: SeamHandoff {
                                player: carried,
                                fractures,
                            },
                            melee: p.melee,
                        },
                        wardrobe: p.wardrobe.ticket(),
                        condition: p.condition.ticket(),
                        dents: state.dents,
                    };
                    if armed || with_companion || p.locals != 0 {
                        let riding = companion::Handoff {
                            actor,
                            bond: p.pet.bond,
                        };
                        if armed || extended {
                            let actor = ArmedHandoff {
                                actor: seating::Handoff {
                                    riding,
                                    locals: p.locals,
                                },
                                hands: p.hands,
                            };
                            if extended {
                                let actor = PetHandoff {
                                    actor,
                                    training,
                                    formation,
                                };
                                if let Some(soil) = soil {
                                    ctx.handoff(player, &target, &PassageHandoff { actor, soil })
                                        .is_ok()
                                } else {
                                    ctx.handoff(player, &target, &actor).is_ok()
                                }
                            } else {
                                ctx.handoff(player, &target, &actor).is_ok()
                            }
                        } else if p.locals != 0 {
                            ctx.handoff(
                                player,
                                &target,
                                &seating::Handoff {
                                    riding,
                                    locals: p.locals,
                                },
                            )
                            .is_ok()
                        } else {
                            ctx.handoff(player, &target, &riding).is_ok()
                        }
                    } else {
                        ctx.handoff(player, &target, &actor).is_ok()
                    }
                } else if let Some(wardrobe) = p.wardrobe.ticket() {
                    ctx.handoff(
                        player,
                        &target,
                        &ConditionHandoff {
                            condition: p.condition.ticket(),
                            actor: CharacterHandoff {
                                fight: MeleeHandoff {
                                    seam: SeamHandoff {
                                        player: carried,
                                        fractures,
                                    },
                                    melee: p.melee,
                                },
                                wardrobe,
                            },
                        },
                    )
                    .is_ok()
                } else if p.melee != melee::Melee::default() {
                    ctx.handoff(
                        player,
                        &target,
                        &MeleeHandoff {
                            seam: SeamHandoff {
                                player: carried,
                                fractures,
                            },
                            melee: p.melee,
                        },
                    )
                    .is_ok()
                } else if fractures.is_empty() {
                    ctx.handoff(player, &target, &carried).is_ok()
                } else {
                    ctx.handoff(
                        player,
                        &target,
                        &SeamHandoff {
                            player: carried,
                            fractures,
                        },
                    )
                    .is_ok()
                }
            } else {
                false
            };
            if arrived {
                p.leaving = true;
                // The destination may load its profile before our queued
                // kill settles. Send that later result to the new room.
                for kill in self.pending.values_mut() {
                    if kill.principal.as_str() == p.principal {
                        kill.reply = Some(target.clone());
                    }
                }
                if let Some(principal) = ctx.verified_principal(player) {
                    let now = Killer::Next {
                        principal,
                        source: target.clone(),
                        name: p.name.clone(),
                        companion: p.companion_credit(),
                    };
                    self.ordnance.leave(player, &now);
                }
                // Mobs chasing it may follow it across, but not to another map.
                let step = (to.0 - rx, to.1 - ry);
                if cross::home_side(step) != 0 {
                    self.departed.push(cross::Departed {
                        player,
                        principal: p.principal.clone(),
                        step,
                        at: (p.state.x, p.state.y),
                        tick: ctx.tick(),
                    });
                }
            } else {
                // The edge of the world: back inside the wall line.
                let line = movement::HALF - PLAYER_RADIUS;
                p.state.x = p.state.x.clamp(-line, line);
                p.state.y = p.state.y.clamp(-line, line);
                p.state.vx = 0.0;
                p.state.vy = 0.0;
            }
        }
    }

    fn resolve_swings(&mut self, ctx: &mut Ctx<'_, Self>, swings: Vec<Swing>) {
        for Swing {
            player,
            timing,
            strike,
            damage,
        } in swings
        {
            let ([x, y, z], (fy, fx)) = (strike.at, strike.face.sin_cos());
            if let Some(timing) = timing {
                self.practice
                    .bash(ctx, &self.players, player, timing, strike);
                if self.bash_mob(ctx, player, strike) {
                    continue;
                }
            }
            if !self.buildings.is_empty() || self.ruin.is_some() {
                if let Some(landing) = rooms::ruin::lands(ctx.colliders(), strike) {
                    let force = damage as f32 / ATTACK_DAMAGE as f32;
                    if !self.hit_street(ctx, landing.hit.point, if force >= 1.5 { 2 } else { 1 }) {
                        let (at, way) = (landing.hit.point, landing.way);
                        self.strike_stones(ctx, player, at, way, force);
                    }
                }
            }
            // A firearm strikes a single exposed body. Only the melee
            // kit sweeps every mob across the arc of a sword cut.
            if timing.is_some() {
                continue;
            }
            for i in 0..self.mobs.len() {
                let m = &mut self.mobs[i];
                if m.state == MobState::Dead || !m.within_melee_height(z) {
                    continue;
                }
                let (_, _, _, radius, _) = tier_stats(m.tier);
                let (dx, dy) = (m.x - x, m.y - y);
                let d = (dx * dx + dy * dy).sqrt();
                if d > ATTACK_RANGE + radius {
                    continue;
                }
                let cos = if d < 1e-3 {
                    1.0
                } else {
                    (dx * fx + dy * fy) / d
                };
                if cos < ATTACK_ARC_COS && d > radius + PLAYER_RADIUS {
                    continue;
                }
                if !self
                    .movement
                    .screened_by_earth([x, y, z + rooms::STRIKE_HEIGHT], m.centre())
                {
                    self.hurt_mob(ctx, Killer::Here(player), i, damage);
                }
            }
        }
    }

    /// `player` deals `damage` to mob `i` (it turns on them; at 0 HP it
    /// dies and the kill is a fact).
    fn hurt_mob(&mut self, ctx: &mut Ctx<'_, Self>, killer: Killer, i: usize, damage: i32) {
        let m = &mut self.mobs[i];
        let dealt = damage.min(m.hp);
        m.hp -= damage;
        if let Killer::Here(player) = killer {
            if matches!(m.state, MobState::Idle | MobState::Return) {
                m.state = MobState::Chase;
                m.target = Some(player);
            }
        }
        if m.hp <= 0 {
            m.hp = 0;
            m.state = MobState::Dead;
            m.respawn_at = ctx.tick()
                + if m.tier == BOSS_TIER {
                    BOSS_RESPAWN_TICKS
                } else {
                    RESPAWN_TICKS
                };
            m.target = None;
            m.follow = None;
            self.encounter.struck(&killer, &self.mobs[i], dealt);
            self.emit_kill(ctx, killer, i);
            self.visitor_fell(ctx, i);
        } else {
            self.encounter.struck(&killer, &self.mobs[i], dealt);
        }
    }

    /// Resolve this tick's ranged shots, **lag-compensated**: each is a ray
    /// from the shooter's eye (its jump height included) along its aim,
    /// tested against the mobs as they were at the shooter's view time
    /// (`client_tick` minus the interpolation delay the shot carries,
    /// `ctx.rewind()`, clamped to `MAX_REWIND_MS`), or against the latest
    /// state with compensation off. Obstacles stop arrows (the room's
    /// colliders, [`Ctx::raycast_where`]). Each shooter gets a verdict
    /// ([`PitEvent::Shot`]).
    fn resolve_fires(&mut self, ctx: &mut Ctx<'_, Self>) {
        let fires = std::mem::take(&mut self.fires);
        let mut verdicts = Vec::with_capacity(fires.len());
        {
            let rewind = ctx.rewind();
            let Some(latest) = rewind.latest().map(|f| f.time()) else {
                return;
            };
            for fire in &fires {
                let ray = Ray::new(fire.origin, fire.dir, RANGE).mask(LASER_MASK);
                let timing = ShotTiming {
                    client_tick: fire.client_tick,
                    interp_delay: Duration::from_millis(fire.delay_ms.into()),
                };
                let resolved = rewind.resolve(timing);
                let (time, age, requested, clamped) = match (fire.compensated, resolved) {
                    (true, Some(r)) => (r.time, r.age, r.requested_age, r.clamped),
                    (_, r) => (
                        latest,
                        Duration::ZERO,
                        r.map_or(Duration::ZERO, |r| r.requested_age),
                        false,
                    ),
                };
                // The beam reflects off the room's geometry (its normals) and
                // stops at the first mob. A mob killed since the shooter's
                // view time lets it through.
                let mobs = &self.mobs;
                let mut trace = bounce(ray, BOUNCES, |leg| {
                    ctx.raycast_where(time, leg, |id| {
                        mobs.get(id as usize - 1)
                            .is_some_and(|m| m.state != MobState::Dead)
                    })
                });
                trace.stop_at(ctx.colliders(), LASER_ENDS);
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
                    .collect::<Vec<_>>();
                let leaves = if trace.entity().is_none() {
                    cross::leaving_leg(fire.origin, &trace, RANGE, BOUNCES)
                } else {
                    None
                };
                verdicts.push((
                    trace.entity(),
                    trace.end,
                    path,
                    age,
                    requested,
                    clamped,
                    leaves,
                ));
            }
        }
        for (fire, (mob, at, path, age, requested, clamped, leaves)) in
            fires.into_iter().zip(verdicts)
        {
            let target = path.first().map_or(at, |p| [p.x, p.y, p.z]);
            self.landscape.laser(fire.origin, target, &self.movement);
            if mob.is_none() && !self.hit_street(ctx, at, 2) {
                if let Some(ruin) = self.ruin.as_mut() {
                    // It ends where it meets a stone, straight or by a bounce.
                    let last = path.len().checked_sub(2).map(|i| &path[i]);
                    let from = last.map_or(fire.origin, |p| [p.x, p.y, p.z]);
                    ruin.shot(Killer::Here(fire.player), from, at, ruin::LASER);
                }
            }
            if let Some(id) = mob {
                self.hurt_mob(
                    ctx,
                    Killer::Here(fire.player),
                    id as usize - 1,
                    RANGED_DAMAGE,
                );
            }
            let (by, companion) = self
                .players
                .get(&fire.player)
                .map(|p| (p.name.clone(), p.companion_credit()))
                .unwrap_or_default();
            let origin = fire.origin;
            let leg = leaves.as_ref();
            let beam = cross::beam(fire.shot, by.clone(), origin, path.clone(), at, mob, leg);
            if let Some(leg) = leaves {
                // Past this room's side: the room beyond resolves the rest.
                let (rx, ry) = self.room.room;
                let to = room_zone((rx + leg.step.0, ry + leg.step.1));
                ctx.send_zone_for(
                    fire.player,
                    &to,
                    &leg.message(ctx.zone_id().to_owned(), fire.shot, by, companion, age),
                );
            }
            // The shooter's own page has drawn it already.
            let everyone = ctx.players().map(|p| Viewer::from(p.id));
            let others: Vec<_> = everyone
                .chain(ctx.observers().map(|o| o.id.into()))
                .filter(|&viewer| viewer != fire.player.into())
                .collect();
            for viewer in others {
                ctx.send(viewer, &beam);
            }
            ctx.send(
                fire.player,
                &PitEvent::Shot {
                    shot: fire.shot,
                    hit: mob,
                    compensated: fire.compensated,
                    age_ms: age.as_secs_f32() * 1000.0,
                    requested_age_ms: requested.as_secs_f32() * 1000.0,
                    clamped: fire.compensated && clamped,
                    x: at[0],
                    y: at[1],
                    z: at[2],
                    path,
                },
            );
        }
    }

    fn step_mobs(&mut self, ctx: &mut Ctx<'_, Self>) {
        let dt = ctx.dt_secs();
        let tick = ctx.tick();
        for p in self.players.values_mut().filter(|p| p.state.air == 0) {
            p.steps.leave([p.state.x, p.state.y, p.state.z]);
        }
        let living: Vec<(PlayerId, f32, f32)> = self
            .players
            .iter()
            .filter(|(_, p)| {
                p.dead_until.is_none()
                    && p.approach.attracts()
                    && self.landscape.exposed(p.state, p.approach.alert > 0)
            })
            .map(|(id, p)| (*id, p.state.x, p.state.y))
            .collect();
        // Resolve support only when a windup will actually land. A jump
        // clears the ring relative to the ground or intact ice surface.
        let slam_lands = self
            .mobs
            .iter()
            .any(|m| m.state == MobState::Windup && m.timer <= 1);
        let low: Vec<(PlayerId, f32)> = if slam_lands {
            self.players
                .iter()
                .filter(|(_, p)| {
                    p.dead_until.is_none()
                        && self.landscape.exposed(p.state, p.approach.alert > 0)
                        && self.landscape.low_for_slam(self.movement.ground(), p.state)
                })
                .map(|(id, p)| (*id, p.state.z))
                .collect()
        } else {
            Vec::new()
        };
        let mut hits: Vec<(PlayerId, i32, usize)> = Vec::new();
        let difficulty = self.world.hood_tier;
        let boss_down = self.world.boss_down;
        // The borough's world event: an invasion (mobs aggro from twice as
        // far and come back at once) or a frenzy (mobs 40 % faster).
        let invasion = self.event() == "invasion";
        let pace = if self.event() == "frenzy" { 1.4 } else { 1.0 } * self.pack.mob_pace;
        let aggro = if invasion { AGGRO * 2.0 } else { AGGRO };
        // A wave comes for the players wherever they stand in its arena.
        let hunting = self.encounter.hunting();
        // Mobs whose target just left through a side follow it; visitors
        // find the player they came after (it crosses at the same time).
        self.pick_follows(tick, &living);
        let mut crossing_now = Vec::new();
        let mut home_now = Vec::new();
        for i in 0..self.mobs.len() {
            if self.mobs[i].away.is_some() {
                continue;
            }
            let tier = self.mobs[i].tier;
            let (_, speed, _, radius, tele) = tier_stats(tier);
            let (max_hp, damage) = (
                pack_hp(tier, difficulty, &self.pack),
                damage(tier, difficulty),
            );
            let m = &self.mobs[i];
            let eye = [m.x, m.y, m.support.z + mob_height(m.tier) * 0.8];
            let visible = |id: &PlayerId| {
                self.players.get(id).is_some_and(|p| {
                    let target = [p.state.x, p.state.y, p.state.z + EYE_HEIGHT];
                    !self.ordnance.obscured(tick, eye, target)
                        && !self.movement.screened_by_earth(eye, target)
                })
            };
            let target_pos = |t: Option<PlayerId>| {
                // A chase can outlive the target's handoff. Only test
                // smoke against bodies still active in this room.
                t.and_then(|t| living.iter().find(|(id, _, _)| *id == t))
                    .filter(|(id, _, _)| visible(id))
                    .map(|(id, x, y)| [*x, *y, self.players[id].state.z])
            };
            let ground = self.movement.ground();
            let noticed = |id: &PlayerId| {
                let s = self.players[id].state;
                visible(id) && !walled(ground, eye, [s.x, s.y, s.z + EYE_HEIGHT])
            };
            let m = &mut self.mobs[i];
            let from = [m.x, m.y];
            let (aggro, leash) = if hunting && !m.guest {
                (f32::INFINITY, f32::INFINITY)
            } else {
                (aggro, LEASH)
            };
            let hurry = if m.state == MobState::Return {
                1.3
            } else {
                pace
            };
            let stride = speed * hurry * m.support.pace * dt;
            m.difficulty = difficulty;
            m.hp_pct = self.pack.mob_hp_pct;
            match m.state {
                MobState::Dead if m.guest => continue,
                MobState::Dead => {
                    // A boss returns only once its hood says so.
                    // An invasion brings the fallen back after a second.
                    let due = tick >= m.respawn_at
                        || (invasion
                            && m.tier != BOSS_TIER
                            && tick + RESPAWN_TICKS >= m.respawn_at.saturating_add(30));
                    if due && !(m.tier == BOSS_TIER && boss_down) {
                        m.generation += 1;
                        m.hp = max_hp;
                        (m.x, m.y) = m.home;
                        m.contact = None;
                        m.thrown = [0.; 2];
                        m.support.z = floor_at(self.movement.ground(), m.x, m.y);
                        m.state = MobState::Idle;
                    }
                    continue;
                }
                MobState::Idle if m.visit.is_some() => m.state = MobState::Return,
                MobState::Idle => {
                    let nearest = living
                        .iter()
                        .map(|(id, x, y)| (*id, dist((m.x, m.y), (*x, *y))))
                        .filter(|(id, d)| *d < aggro && (hunting || noticed(id)))
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((id, _)) = nearest {
                        m.state = MobState::Chase;
                        m.target = Some(id);
                    } else if dist((m.x, m.y), m.wander) < 0.3 {
                        let a = ctx.rng().next_f32() * std::f32::consts::TAU;
                        let r = ctx.rng().next_f32() * 2.5;
                        let m = &mut self.mobs[i];
                        m.wander = (m.home.0 + r * a.cos(), m.home.1 + r * a.sin());
                    } else {
                        let (wx, wy) = m.wander;
                        m.face = step_toward(&mut m.x, &mut m.y, wx, wy, m.support.pace * dt);
                    }
                }
                MobState::Chase => match target_pos(m.target) {
                    Some([tx, ty, tz]) if dist(m.home, (m.x, m.y)) < leash => {
                        let reach = radius + PLAYER_RADIUS + 0.6;
                        if dist((m.x, m.y), (tx, ty)) <= reach
                            && m.within_slam_height(tz)
                            && !walled(ground, m.centre(), [tx, ty, tz + rooms::STRIKE_HEIGHT])
                        {
                            m.state = MobState::Windup;
                            m.timer = WINDUP_TICKS;
                            m.face = (ty - m.y).atan2(tx - m.x);
                        } else {
                            m.face = step_toward(&mut m.x, &mut m.y, tx, ty, stride);
                        }
                    }
                    _ => match cross::follow_step(m, radius, stride, tick) {
                        cross::Followed::Moving => {}
                        cross::Followed::AtExit => crossing_now.push(i),
                        cross::Followed::GaveUp => {
                            m.state = MobState::Return;
                            m.target = None;
                        }
                    },
                },
                MobState::Windup => {
                    m.timer = m.timer.saturating_sub(1);
                    if m.timer == 0 {
                        let mut staggered = false;
                        for (id, x, y) in &living {
                            if dist((m.x, m.y), (*x, *y)) <= tele + PLAYER_RADIUS * 0.5
                                && low.iter().any(|(player, z)| {
                                    player == id && m.within_slam_height(*z) && {
                                        let at = [*x, *y, *z + rooms::STRIKE_HEIGHT];
                                        !self.movement.screened_by_earth(m.centre(), at)
                                            && !walled(ground, m.centre(), at)
                                    }
                                })
                            {
                                let p = self.players.get_mut(id).expect("living player");
                                let source = [m.x - x, m.y - y];
                                let hit = p.defend(source, damage);
                                staggered |= hit.parried;
                                let received = hit.damage;
                                if received > 0 || hit.blocked || hit.parried {
                                    let sector =
                                        game_sim::vesper::condition::Body::sector(p.face, source);
                                    hits.push((*id, received, sector));
                                }
                            }
                        }
                        m.state = MobState::Recover;
                        m.timer = RECOVER_TICKS + if staggered { melee::STAGGER_TICKS } else { 0 };
                    }
                }
                MobState::Recover => {
                    m.timer = m.timer.saturating_sub(1);
                    if m.timer == 0 {
                        m.state = MobState::Chase;
                    }
                }
                MobState::Return => {
                    let (hx, hy) = m.home;
                    m.face = step_toward(&mut m.x, &mut m.y, hx, hy, stride);
                    if m.tier != BOSS_TIER {
                        m.hp = (m.hp + 1).min(max_hp);
                    }
                    if dist((m.x, m.y), m.home) < 0.3 {
                        if m.visit.is_some() {
                            // A visitor back where it came in: it goes home.
                            home_now.push(i);
                        }
                        m.state = MobState::Idle;
                        m.wander = m.home;
                    }
                }
            }
            let m = &self.mobs[i];
            let goal = match m.state {
                MobState::Chase => match (&m.follow, m.target) {
                    (Some(f), _) => Some(([f.exit.0, f.exit.1, m.support.z], None)),
                    (None, Some(t)) if living.iter().any(|(id, ..)| *id == t) => {
                        let p = &self.players[&t];
                        Some(([p.state.x, p.state.y, p.state.z], Some(&p.steps)))
                    }
                    _ => None,
                },
                MobState::Return => {
                    let (x, y) = m.home;
                    Some(([x, y, floor_at(self.movement.ground(), x, y)], None))
                }
                _ => None,
            };
            let thrown = self.mobs[i].thrown;
            let goal = goal.filter(|_| thrown == [0.; 2]);
            let goal = goal.map(|(place, steps)| detour::Goal {
                place,
                steps,
                stride,
                tick,
            });
            let m = &mut self.mobs[i];
            m.x += thrown[0] * dt;
            m.y += thrown[1] * dt;
            m.thrown = thrown.map(|v| if v.abs() < 0.3 { 0. } else { v * 0.85 });
            m.tread(&self.movement, from, goal);
            // Mobs stay in their room (open sides have no wall to stop them).
            self.mobs[i].settle_horizontal(ctx.colliders(), radius);
        }
        // Light separation so a pack does not stack on one spot.
        let mut separated = false;
        let stood: Vec<_> = self.mobs.iter().map(|m| [m.x, m.y]).collect();
        for i in 0..self.mobs.len() {
            for j in (i + 1)..self.mobs.len() {
                let (a, b) = (&self.mobs[i], &self.mobs[j]);
                if a.state == MobState::Dead || b.state == MobState::Dead || !a.minds(b) {
                    continue;
                }
                let min = tier_stats(a.tier).3 + tier_stats(b.tier).3;
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let d = (dx * dx + dy * dy).sqrt();
                if d < min && d > 1e-4 {
                    if self.movement.screened_by_earth(a.centre(), b.centre()) {
                        continue;
                    }
                    let push = (min - d) * 0.5;
                    let (nx, ny) = (dx / d * push, dy / d * push);
                    self.mobs[i].x -= nx;
                    self.mobs[i].y -= ny;
                    self.mobs[j].x += nx;
                    self.mobs[j].y += ny;
                    separated = true;
                }
            }
        }
        // Separation can push a mob through a retaining wall or out of its
        // room. Restore collision clearance before sampling vertical support.
        if separated {
            for (mob, from) in self.mobs.iter_mut().zip(stood) {
                if mob.state == MobState::Dead {
                    continue;
                }
                let radius = tier_stats(mob.tier).3;
                [mob.x, mob.y] = self.movement.tread_at(
                    from,
                    [mob.x, mob.y],
                    radius,
                    mob.support.z,
                    mob_height(mob.tier),
                );
                mob.settle_horizontal(ctx.colliders(), radius);
            }
        }
        self.refresh_mob_supports();
        for i in crossing_now {
            self.start_crossing(ctx, i);
        }
        for i in home_now {
            self.visitor_home(ctx, i);
        }
        for (id, damage, sector) in hits {
            self.hurt_player(ctx, id, damage, sector);
        }
    }

    /// What got through a player's guard reaches them.
    fn hurt_player(&mut self, ctx: &mut Ctx<'_, Self>, id: PlayerId, damage: i32, sector: usize) {
        let Some(p) = self.players.get_mut(&id) else {
            return;
        };
        if p.dead_until.is_some() {
            return;
        }
        let damage = p.pet.guarded_damage(damage);
        p.condition
            .strike(ctx.unix_ms(), p.wardrobe.kit(), sector, damage);
        p.hp -= damage;
        if p.hp <= 0 {
            p.hp = 0;
            p.state.vx = 0.;
            p.state.vy = 0.;
            p.dead_until = Some(self.tick + PLAYER_RESPAWN_TICKS);
            p.melee = melee::Melee::default();
            for m in &mut self.mobs {
                if m.target == Some(id) {
                    m.target = None;
                }
            }
            ctx.send(
                id,
                &PitEvent::Died {
                    respawn_ms: (PLAYER_RESPAWN_TICKS * 1000 / 30) as u32,
                },
            );
        }
    }

    fn measure_tick(&mut self, now: Duration) {
        if let Some(last) = self.last_tick {
            let ms = now.saturating_sub(last).as_secs_f32() * 1000.0;
            self.tick_ms = if self.tick_ms == 0.0 {
                ms
            } else {
                self.tick_ms * 0.9 + ms * 0.1
            };
            self.tick_max_window = self.tick_max_window.max(ms);
            self.window_ticks += 1;
            if self.window_ticks >= 30 {
                self.tick_max_ms = self.tick_max_window;
                self.tick_max_window = 0.0;
                self.window_ticks = 0;
            }
        }
        self.last_tick = Some(now);
    }

    /// Admit `player` at `state` with the supplied combat state and greet it.
    fn admit(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        player: PlayerId,
        state: MoveState,
        combat: PlayerCombat,
    ) {
        let (principal, name) = ctx
            .player(player)
            .map(|p| {
                (
                    p.principal.clone(),
                    p.name.clone().unwrap_or_else(|| p.principal.clone()),
                )
            })
            .unwrap_or_default();
        let entity = EntityId(1000 + player.0);
        self.players.insert(
            player,
            Player {
                id: entity,
                principal,
                wardrobe: wardrobe::Wardrobe::new(&name),
                pet: Default::default(),
                hands: arms::Hands::default(),
                match_kit: arms::Loadout::default(),
                stride: arms::Stride::default(),
                condition: condition::Condition::default(),
                name,
                state,
                pilot: flight::Pilot::default(),
                hp: combat.hp,
                face: combat.face,
                swing_cd: combat.swing_cd,
                swing_anim: combat.swing_anim,
                pull: None,
                locals: 0,
                melee: melee::Melee::default(),
                dead_until: None,
                level: combat.level,
                regen: combat.regen,
                fire_cd: combat.fire_cd,
                shot_anim: combat.shot_anim,
                approach: Approach::default(),
                steps: Default::default(),
                moved: false,
                leaving: false,
                told_stale: false,
                waiting_for_driver: None,
            },
        );
        self.greet(ctx, player);
    }

    /// Tell the player which entity it controls and where it is.
    fn greet(&mut self, ctx: &mut Ctx<'_, Self>, player: PlayerId) {
        self.greet_duel();
        let Some(p) = self.players.get(&player) else {
            return;
        };
        self.ordnance.greet(ctx, player);
        self.practice.greet(ctx, player);
        let (entity, state) = (p.id, p.state);
        ctx.set_view(player, View::new(state.x, state.y, self.interest_radius()));
        ctx.send(
            player,
            &PitEvent::Hello {
                entity: entity.get(),
                half: movement::HALF,
                attack_range: ATTACK_RANGE,
                attack_arc_cos: ATTACK_ARC_COS,
                room_x: self.room.room.0,
                room_y: self.room.room.1,
                seed: self.room.seed,
                clock_origin_ms: ctx.unix_ms().saturating_sub(ctx.now().as_millis() as u64),
                restored: self.restored,
                room_kills: self.kills,
                view_radius: self.interest_radius(),
            },
        );
        ctx.send(player, &PitEvent::World(self.world.clone()));
        p.wardrobe.send(ctx, player, "current");
        p.pet.training.send(ctx, player, 0);
    }
}

mod arms;
mod blast;
mod camp;
mod companion;
mod progress;
mod training;
pub use arms::duel::MatchFighter;
pub use arms::GunLeg;
pub use companion::{CompanionRules, CompanionSkill};
pub use progress::KillUpdate;
pub use training::BondRank;
mod airfield;
mod condition;
mod cross;
mod detour;
mod encounter;
mod fence;
mod fight;
mod footsteps;
pub use fight::FightView;
mod landscape;
mod melee;
#[cfg(test)]
mod mob_support_tests;
mod ruin;
mod seating;
mod traffic;
pub use traffic::ApproachingVehicle;
mod transfer;
mod wardrobe;

impl Zone for MobPit {
    type Config = RoomConfig;
    type Input = PitInput;
    type Timer = ();
    type Message = PitMessage;

    fn schema() -> EntitySchema {
        schema![
            PlayerView,
            MobView,
            PillarView,
            PitView,
            FirePatchView,
            LooseView,
            RuinView,
            CampView,
            encounter::LootView,
            seating::RiderView,
            HandsView,
            airfield::AircraftView,
            FightView
        ]
    }

    fn entities() -> Entities<Self> {
        Entities::new()
            .each(|z: &Self| &z.players)
            .each(|z: &Self| &z.mobs)
            .each(|z: &Self| &z.pillars)
            .each(|z: &Self| &z.encounter.drops)
            .one(|z: &Self| z)
    }

    fn replicate(&self, out: &mut WorldView) {
        if let Some(fleet) = &self.fleet {
            fleet.replicate(out);
            return;
        }
        // Independent entities let the normal delta stream send only
        // changed cells and produce explicit removals. New
        // viewers receive all currently projected cells in their baseline.
        self.fights.replicate(out);
        for row in self.landscape.woods.fire_patches() {
            out.add(
                FIRE_PATCH_ENTITY_BASE + u32::from(row.index),
                &FirePatchView {
                    data: row.data.clone(),
                },
            );
        }
        for p in self.players.values() {
            if p.dead_until.is_none() && p.state.drive == 0 && p.hands.visible() != 0 {
                out.add(
                    0x20000 + p.id.0,
                    &HandsView {
                        owner: p.id.0,
                        weapon: p.hands.weapon(),
                    },
                );
            }
        }
        for rider in &self.street.alighting {
            rider.replicate(out);
        }
        for (id, part) in self.ruin.iter().flat_map(ruin::Ruin::parts) {
            out.add(id, &part);
        }
        for (id, part) in self.ruin.iter().flat_map(ruin::Ruin::camps) {
            out.add(id, &part);
        }
        for (id, stone) in self.ruin.iter().flat_map(ruin::Ruin::views) {
            out.add(id, &stone);
        }
    }

    fn on_create(ctx: &mut Ctx<'_, Self>, room: RoomConfig) -> Self {
        let context = PitRoomContext {
            seed: room.seed,
            x: room.room.0,
            y: room.room.1,
        };
        let mut movement = RoomMovement::new(context);
        if !movement.layout().city.is_empty() {
            movement.start_taxi();
        }
        let layout = movement.layout();
        let pillars = Pillar::of(&layout.obstacles);
        let landscape = landscape::Landscape::new(context, layout, &movement, ctx.unix_ms());
        ctx.set_colliders(movement.colliders());
        let mut mobs: Vec<Mob> = layout
            .mobs
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let home = (slot.x, slot.y);
                let mut mob = Mob {
                    id: EntityId(i as u32 + 1),
                    tier: slot.tier,
                    home,
                    x: home.0,
                    y: home.1,
                    support: rooms::living::MobSupport::default(),
                    contact: None,
                    face: 0.0,
                    hp: pack_hp(slot.tier, 0, &content_pack(ctx.content_version())),
                    state: MobState::Idle,
                    timer: 0,
                    target: None,
                    generation: 0,
                    respawn_at: 0,
                    wander: home,
                    difficulty: 0,
                    hp_pct: content_pack(ctx.content_version()).mob_hp_pct,
                    guest: false,
                    visit: None,
                    away: None,
                    follow: None,
                    way: Default::default(),
                    thrown: [0.; 2],
                };
                mob.refresh_support(&landscape, movement.ground());
                mob
            })
            .collect();
        let encounter = encounter::Encounter::new(room.seed, room.room, &layout.holes, &mut mobs);
        Self {
            encounter,
            room,
            fleet: (room.room == flight::ROOM).then(airfield::Fleet::default),
            ruin: (movement.ruin()).map(|plan| ruin::Ruin::new(plan, movement.walls())),
            camps: camp::Camps::default(),
            buildings: city::buildings(context.seed, (context.x, context.y)),
            city_damage: city::Damage::default(),
            city_changed: false,
            walls_changed: false,
            walls_told: [0; 4],
            street: traffic::Street::new(&context, !layout.city.is_empty()),
            landscape,
            players: BTreeMap::new(),
            credits: InputCredits::new(MAX_CREDITS).with_handoff(MAX_INPUTS_PER_ADVANCE),
            mobs,
            pillars,
            movement,
            earth: Vec::new(),
            runoff: Default::default(),
            departed: Vec::new(),
            transfers: TransferIds::default(),
            pending: HashMap::new(),
            facts_queued: 0,
            last_tick: None,
            tick_ms: 0.0,
            tick_max_ms: 0.0,
            tick_max_window: 0.0,
            window_ticks: 0,
            committed: 0,
            kills: 0,
            restored: false,
            tick: 0,
            parked: Vec::new(),
            world: {
                let hood = hood_of(room.room);
                let borough = borough_of(hood);
                WorldTiers {
                    hood_x: hood.0,
                    hood_y: hood.1,
                    borough_x: borough.0,
                    borough_y: borough.1,
                    ..WorldTiers::default()
                }
            },
            awake_reported: false,
            fires: Vec::new(),
            ordnance: Default::default(),
            practice: arms::Practice::for_room(room.room),
            fights: fight::Fights::default(),
            pack: content_pack(ctx.content_version()),
        }
    }

    fn on_join(&mut self, ctx: &mut Ctx<'_, Self>, player: PlayerId) {
        // Back where it last stood here (see `Parked`), else a spawn point.
        let principal = ctx
            .player(player)
            .map(|p| p.principal.clone())
            .unwrap_or_default();
        let (state, hp, face) = self.unpark(&principal).unwrap_or_else(|| {
            if let Some(fleet) = &mut self.fleet {
                if self.players.is_empty() {
                    fleet.prepare_apron();
                }
                (
                    flight::spawn(player.0),
                    PLAYER_HP,
                    std::f32::consts::FRAC_PI_2,
                )
            } else {
                // A fresh visitor can share a preferred entrance with an
                // earlier arrival. Keep them clear of other players and
                // committed throws. A saved position still wins above.
                let state = self.fights.arrival(self, player, ctx.colliders());
                (state, PLAYER_HP, 0.0)
            }
        });
        self.admit(ctx, player, state, PlayerCombat::fresh(hp, face));
    }

    fn on_reconnected(&mut self, ctx: &mut Ctx<'_, Self>, player: PlayerId) {
        // A gate reload can cut the connection between Welcome (the
        // reconnect token) and Hello (the entity id needed for prediction).
        self.greet(ctx, player);
    }

    /// A reloaded page (a fresh ticket for a slot this principal still
    /// holds): the same body, only the new client session is greeted.
    fn on_rejoin(&mut self, ctx: &mut Ctx<'_, Self>, player: PlayerId) {
        let name = ctx.player(player).and_then(|p| p.name.clone());
        match self.players.get_mut(&player) {
            Some(p) if !p.leaving => {
                if let Some(name) = name {
                    p.name = name;
                }
                p.swing_anim = 0;
                p.hands.new_session();
                self.greet(ctx, player);
            }
            _ => {
                self.on_leave(ctx, player, LeaveReason::Rejoined);
                self.on_join(ctx, player);
            }
        }
    }

    fn on_handoff_join(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        player: PlayerId,
        from_zone: &str,
        carried: Vec<u8>,
    ) {
        // A doorway bounce can replace an existing slot during reconnect
        // grace. Never inherit a balance from its previous stay here.
        self.credits.remove(player);
        self.fights.remove(player);
        let transfer::Arrival {
            transfer: (state, credits, combat, approach, fractures, melee),
            outfit: ticket,
            condition,
            bond,
            locals,
            hands,
            training,
            formation,
            soil,
        } = transfer::unpack(&carried);
        self.landscape.advance(ctx);
        // The handoff can overtake both the live and durable notices.
        // Install the floor before validating the incoming foot height.
        if let Some(soil) = soil {
            self.receive_passage(ctx, from_zone, soil);
        }
        self.landscape.apply_carried_fractures(from_zone, fractures);
        if let Some(budget) = credits {
            self.credits.resume(ctx, player, budget);
        }
        let mut at = state
            .filter(|s| admissible_with_open(s, self.movement.open()))
            // Low positions are valid on a submerged bed. Never admit a
            // carried player below the receiving floor or inside a trench.
            .filter(|s| {
                let ground = self.movement.ground();
                let at = [s.x, s.y];
                let above_bed = s.z >= 0.
                    || ground
                        .ground_at(at, GROUND_MASK)
                        .is_some_and(|g| s.z + 0.02 >= g.height);
                // A low position can be on any deck. Leave room for a
                // crouch but reject a torso embedded in a retained slab.
                above_bed
                    && (!self.movement.cuts().has_gallery()
                        || !ground.overlaps(
                            at,
                            0.01,
                            [s.z + 0.02, s.z + PLAYER_HEIGHT * 0.65],
                            rooms::LAYER_SOIL,
                        ))
            })
            .map(|s| {
                rooms::canonicalize(MoveState {
                    buf: if s.drive == 0 {
                        s.buf.min(rooms::JUMP_BUFFER)
                    } else {
                        s.buf
                    },
                    ..s
                })
            })
            .unwrap_or_else(|| spawn_state(player, self.movement.ground(), self.room.room));
        // Admission can trail departure by several water updates. Keep
        // the signed motion and travel mode but start prediction with
        // this room's live stage, current and support under the hull.
        if self.fleet.is_some() {
            at = flight::spawn(player.0);
        } else {
            at.ambient = self.landscape.ambient(at);
        }
        // A reconnect-grace slot can still exist after a doorway bounce.
        // The new signed payload owns combat state, including when returning.
        let previous = self.players.remove(&player);
        if let (Some(fleet), Some(p)) = (&mut self.fleet, &previous) {
            fleet.release(p);
        }
        let combat = combat
            .unwrap_or_else(|| PlayerCombat::fresh(previous.map_or(PLAYER_HP, |p| p.hp), 0.0));
        if let Some(principal) = ctx.player(player).map(|p| p.principal.clone()) {
            // It arrives from elsewhere: an old place here is stale.
            self.parked.retain(|p| p.principal != principal);
        }
        self.admit(ctx, player, at, combat);
        if let Some(p) = self.players.get_mut(&player) {
            p.approach = approach;
            if self.fleet.is_none() {
                p.pet.bond = bond;
                p.pet.training.arrive(ctx, player, training);
            }
            if let Some(v) = Vehicle::of(at) {
                p.locals =
                    locals & v.drive.kind().unwrap().seats() & !rooms::street::Seat::DRIVER.mask();
            }
            p.melee = melee;
            p.hands = hands;
            if let Some(ticket) = ticket {
                p.wardrobe.arrive(ctx, player, ticket);
            }
            if let Some(condition) = condition {
                p.condition.arrive(condition, ctx.unix_ms());
            }
            p.wardrobe.movement(&mut p.state);
        }
        self.place_companion(player, ctx.colliders(), formation);
    }

    fn on_leave(&mut self, ctx: &mut Ctx<'_, Self>, player: PlayerId, reason: LeaveReason) {
        self.credits.remove(player);
        self.fights.remove(player);
        if let Some(g) = self.practice.duel.as_deref_mut() {
            g.leave(player);
        }
        let mut left = self.players.remove(&player);
        if let (Some(fleet), Some(p)) = (&mut self.fleet, &left) {
            fleet.release(p);
        }
        if reason != LeaveReason::Handoff {
            if let Some(p) = left.as_mut().filter(|p| p.state.drive != 0 && !p.leaving) {
                let walk = self
                    .movement
                    .leave_vehicle(p.state)
                    .unwrap_or_else(|| spawn_state(player, self.movement.ground(), self.room.room));
                self.movement.transfer_vehicle(p.state, walk, &mut p.locals);
                ctx.set_colliders(self.movement.colliders());
                p.state = walk;
            }
        }
        // The last one out ends a run, unless it is only reconnecting.
        if self.players.is_empty() && reason != LeaveReason::Rejoined {
            self.encounter.abandon(&mut self.mobs);
        }
        // Its place is kept unless it moved on (a doorway) or is rejoining.
        if !matches!(reason, LeaveReason::Handoff | LeaveReason::Rejoined) {
            if let Some(parked) = left.as_ref().and_then(|p| self.parked_of(p)) {
                self.park(parked);
            }
        }
        // Through a side, its chasers keep it as their target for a tick:
        // they may follow it across (`cross`). Player ids are not reused.
        if reason == LeaveReason::Handoff {
            return;
        }
        for m in &mut self.mobs {
            if m.target == Some(player) {
                m.target = None;
            }
        }
    }

    /// The entrance is the safe room of a live content update: a client on
    /// older content is let in there (and only there) and reloaded.
    fn is_gate(&self) -> bool {
        self.room.room == (0, 0)
    }

    /// A live content update: the room runs the new pack from this tick
    /// (facts and stamps carry the new version).
    fn on_content_version_changed(&mut self, _ctx: &mut Ctx<'_, Self>, _from: &str, to: &str) {
        self.pack = content_pack(to);
        for p in self.players.values_mut() {
            p.told_stale = false;
        }
    }

    /// A watcher (a player next door, a board page): the whole room, until
    /// it says where it stands (`Focus`: then [`VIEW_RADIUS`] around it, as
    /// in its own room, by the default `on_observer_focus`).
    fn on_observe(&mut self, ctx: &mut Ctx<'_, Self>, observer: ObserverId) {
        ctx.set_view(observer, View::new(0.0, 0.0, WATCH_RADIUS));
    }

    fn observer_patch_stride(&self, view: View, rates: distributed_game::UpdateRates) -> u32 {
        if self.fleet.is_some() {
            return 1;
        }
        // Distance to the closest point of the room, including its corners.
        // Inside the near band a doorway is already at full player cadence.
        let half = rooms::ROOM_SIZE / 2.0;
        let distance = view.distance(view.x.clamp(-half, half), view.y.clamp(-half, half));
        rates.interval(distance, view.radius)
    }

    /// Room `(x, y)` is centred at world `(x, y) × ROOM_SIZE`: clients focus
    /// the rooms they watch from the player's position by themselves.
    fn origin(&self) -> Option<Origin> {
        let (x, y) = self.room.room;
        let size = f64::from(rooms::ROOM_SIZE);
        Some(Origin::new(f64::from(x) * size, f64::from(y) * size))
    }

    fn view_radius(&self) -> Option<f32> {
        Some(self.interest_radius())
    }

    fn decode_input(&self, _player: PlayerId, payload: &[u8]) -> Option<PitInput> {
        PitInput::from_payload(payload)
    }

    fn on_tick(&mut self, ctx: &mut Ctx<'_, Self>) {
        self.tick = ctx.tick();
        if !self.awake_reported {
            self.report_awake(ctx);
        }
        self.measure_tick(ctx.now());
        if self.fleet.is_some() {
            self.step_players(ctx);
            for (id, p) in &mut self.players {
                p.condition.flush(ctx, *id);
            }
            return;
        }
        self.landscape.advance(ctx);
        if self.tick.is_multiple_of(3) {
            if self
                .runoff
                .advance(&mut self.movement, |p| self.landscape.regional_level(p))
            {
                self.landscape.flood(ctx, &self.runoff, &self.movement);
            }
            let sent = ctx.unix_ms();
            for ((dx, dy), lanes) in self.runoff.offers(sent) {
                let (x, y) = self.room.room;
                let to = room_zone((x + dx, y + dy));
                ctx.send_zone(
                    &to,
                    &PitMessage::WaterEdge {
                        seed: self.room.seed,
                        sent,
                        lanes,
                    },
                );
            }
        }
        let (swings, charges) = self.step_players(ctx);
        // A tide update or a player's fracture may change support before
        // this tick's melee and movement. Static contact is cached by point.
        self.refresh_mob_supports();
        // Shots first, against the history up to the previous tick (what
        // the shooters were shown), then the melee swings.
        self.resolve_fires(ctx);
        for charge in charges {
            self.detonate(ctx, charge);
        }
        self.step_duel(ctx, ctx.unix_ms());
        self.step_ordnance(ctx);
        self.practice.record(ctx, &self.players);
        self.resolve_swings(ctx, swings);
        self.step_fights(ctx);
        self.step_companions(ctx);
        self.step_camps(ctx);
        self.advance_ruin(ctx);
        self.step_encounter(ctx);
        self.step_mobs(ctx);
        for (id, p) in &mut self.players {
            if !p.leaving {
                p.condition.flush(ctx, *id);
            }
        }
        self.walk_through_doorways(ctx);
        self.keep_crossings(ctx);
        self.landscape.publish_fire_seams(ctx);
        self.facts_queued = ctx.facts_queued();
    }

    fn on_zone_message(&mut self, ctx: &mut Ctx<'_, Self>, from: &ZoneSender, message: PitMessage) {
        if rooms::arms::yard::practice(self.room.room)
            || parse_room(&from.zone).is_some_and(rooms::arms::yard::practice)
        {
            return;
        }
        match message {
            PitMessage::KillSettled(update) => self.receive_kill(ctx, from, update),
            PitMessage::SeamView { .. } => {}
            PitMessage::Passage(soil) => self.receive_passage(ctx, &from.zone, soil),
            PitMessage::WaterEdge { seed, sent, lanes } => {
                let Some((x, y)) = parse_room(&from.zone) else {
                    return;
                };
                let (rx, ry) = self.room.room;
                let step = (x.saturating_sub(rx), y.saturating_sub(ry));
                if seed == self.room.seed
                    && self
                        .runoff
                        .receive(&mut self.movement, step, sent, &lanes, |p| {
                            self.landscape.regional_level(p)
                        })
                {
                    self.landscape.flood(ctx, &self.runoff, &self.movement);
                }
            }
            PitMessage::Wall(wall) if parse_room(&from.zone) == Some((wall.x, wall.y)) => {
                self.hear_walls(&[wall]);
            }
            PitMessage::Approach(hint) => self.receive_approach(from, ctx.unix_ms(), hint),
            PitMessage::FireContact(packet) => self.landscape.receive_contact(ctx, from, packet),
            PitMessage::FireDouse { x, y, tick, serial } => {
                self.landscape.advance(ctx);
                self.landscape
                    .receive_douse(ctx, from, [x, y], tick, serial);
            }
            PitMessage::IceFracture { x, y, cell, until } => {
                self.landscape.advance(ctx);
                self.landscape.receive_fracture(from, x, y, cell, until);
                self.refresh_mob_supports();
            }
            PitMessage::Ember { lane, hops, sent } => {
                self.landscape.advance(ctx);
                self.landscape.receive(from, lane, hops, sent);
                self.refresh_mob_supports();
            }
            other => self.take_next_door(ctx, from, other),
        }
    }

    fn on_message(&mut self, ctx: &mut Ctx<'_, Self>, message: PitMessage) {
        // One tier pushed: the room's world with that tier replaced.
        let message = match message {
            PitMessage::SeamView {
                fractures,
                embers,
                soil,
                walls,
            } => {
                self.landscape.advance(ctx);
                self.landscape.apply_seams(fractures, embers);
                self.merge_passages(ctx, soil);
                self.hear_walls(&walls);
                self.refresh_mob_supports();
                return;
            }
            PitMessage::Hood {
                tier,
                boss_down,
                last_by,
            } => PitMessage::World(WorldTiers {
                hood_tier: tier,
                boss_down,
                last_by,
                ..self.world.clone()
            }),
            PitMessage::Borough {
                bosses_down,
                weather,
                event,
                event_until_ms,
                hoods_down,
            } => PitMessage::World(WorldTiers {
                borough_bosses_down: bosses_down,
                weather,
                event,
                event_until_ms,
                hoods_down,
                ..self.world.clone()
            }),
            PitMessage::City {
                bosses_down,
                banner,
            } => PitMessage::World(WorldTiers {
                city_bosses_down: bosses_down,
                banner,
                ..self.world.clone()
            }),
            message => message,
        };
        match message {
            PitMessage::Loaded {
                principal,
                xp,
                level,
                kills,
                revision,
                look,
                gear,
                physique,
                companion,
                companion_stamp,
                companion_ready_ms,
                bonds,
                wear_version,
                marked_ms,
                marks,
                cloth,
                armor,
                loot,
                pieces,
            } => {
                let Some(id) = self.player_by_principal(&principal) else {
                    return;
                };
                if let Some(p) = self.players.get_mut(&id) {
                    p.level = p.level.max(level);
                    // The flight room uses island coordinates and has no
                    // combat floor. Keep the account's selection for home.
                    if self.fleet.is_none() {
                        p.pet.training.load(ctx, id, bonds);
                        p.pet.load(
                            companion,
                            companion_stamp,
                            companion_ready_ms,
                            ctx.unix_ms(),
                        );
                    }
                    p.condition.load(
                        condition::Record {
                            wear_version,
                            marked_ms,
                            marks,
                            cloth,
                            armor,
                            pieces,
                        },
                        ctx.unix_ms(),
                    );
                    let stale = kills < p.wardrobe.current.kills;
                    p.wardrobe.load(
                        ctx,
                        id,
                        wardrobe::Character {
                            look,
                            gear,
                            physique,
                            kills,
                            revision,
                            loot,
                        },
                    );
                    p.wardrobe.movement(&mut p.state);
                    if stale {
                        return;
                    }
                }
                ctx.send(id, &Self::profile_event(xp, level.max(1), kills, "cell"));
            }
            // Mapped to `World` above.
            PitMessage::Hood { .. } | PitMessage::Borough { .. } | PitMessage::City { .. } => {}
            message @ (PitMessage::World(_) | PitMessage::WorldKeepCity(_)) => {
                let (world, keep_city) = match message {
                    PitMessage::World(world) => (world, false),
                    PitMessage::WorldKeepCity(world) => (world, true),
                    _ => unreachable!(),
                };
                // Only the hood, borough and city this room belongs to.
                // A fall reported here may not have reached the hood yet:
                // tiers never go down, and a boss that died here stays down
                // until its time is up.
                let tick = self.tick;
                let fallen_here = self.mobs.iter().any(|m| {
                    m.tier == BOSS_TIER && m.state == MobState::Dead && tick < m.respawn_at
                });
                let world = WorldTiers {
                    hood_x: self.world.hood_x,
                    hood_y: self.world.hood_y,
                    borough_x: self.world.borough_x,
                    borough_y: self.world.borough_y,
                    hood_tier: world.hood_tier.max(self.world.hood_tier),
                    boss_down: world.boss_down || fallen_here,
                    ..world
                };
                let world = if keep_city {
                    WorldTiers {
                        city_bosses_down: self.world.city_bosses_down,
                        banner: self.world.banner.clone(),
                        ..world
                    }
                } else {
                    world
                };
                if world != self.world {
                    self.world = world;
                    ctx.broadcast(&PitEvent::World(self.world.clone()));
                }
            }
            // Only from the rooms next door (`on_zone_message`), never a
            // service.
            PitMessage::SeamView { .. }
            | PitMessage::Passage(_)
            | PitMessage::WaterEdge { .. }
            | PitMessage::Wall(_)
            | PitMessage::Blow(_)
            | PitMessage::IceFracture { .. }
            | PitMessage::Ember { .. }
            | PitMessage::FireContact(_)
            | PitMessage::FireDouse { .. }
            | PitMessage::KillSettled(_)
            | PitMessage::GunLeg(_)
            | PitMessage::LaserLeg { .. }
            | PitMessage::Approach(_)
            | PitMessage::MobArrive { .. }
            | PitMessage::MobBeat { .. }
            | PitMessage::MobLease { .. }
            | PitMessage::MobRecall { .. }
            | PitMessage::MobHome { .. }
            | PitMessage::MobFell { .. } => {}
        }
    }

    fn on_fact_settled(&mut self, ctx: &mut Ctx<'_, Self>, settlement: FactSettlement) {
        if settlement.is::<mobpit_crawler::EquipCharmInput>() {
            self.settle_charm(ctx, settlement);
            return;
        }
        if settlement.is::<mobpit_crawler::SaveCompanionInput>() {
            return;
        }
        if settlement.is::<mobpit_crawler::SaveConditionInput>() {
            self.settle_condition(ctx, settlement);
            return;
        }
        if settlement.is::<mobpit_crawler::SaveCharacterInput>() {
            self.settle_character(ctx, settlement);
            return;
        }
        if settlement.is::<mobpit_crawler::LootItemInput>() {
            self.settle_loot(ctx, settlement);
            return;
        }
        // The host's own lifecycle facts (presence) are not kills.
        if settlement.command == crate::seams::COMMAND
            || distributed_game::lifecycle::LIFECYCLE_COMMANDS
                .contains(&settlement.command.as_str())
        {
            return;
        }
        self.settle_kill(ctx, settlement);
    }

    /// The mobs' hit capsules each tick (ranged lag compensation).
    fn record_rewind(&self, frame: &mut RewindFrame) {
        for m in self.mobs.iter().filter(|m| m.state != MobState::Dead) {
            let half = mob_height(m.tier) / 2.0;
            // Match the replicated actor's feet, including ice and buoyancy.
            frame.push(Historic::capsule(
                m.id.get(),
                [m.x, m.y, m.support.z + half],
                half,
                tier_stats(m.tier).3,
            ));
        }
    }

    fn pending_work(&self) -> Option<impl std::fmt::Display + '_> {
        // A crossing in flight (a mob following, away or visiting) keeps the
        // room ticking: beats, leases and graces run on its clock.
        use std::fmt::{Display, Formatter, Result};
        enum Work<'a> {
            Crossing(cross::Crossings<'a>),
            Seam(&'static str),
        }
        impl Display for Work<'_> {
            fn fmt(&self, f: &mut Formatter<'_>) -> Result {
                match self {
                    Self::Crossing(c) => c.fmt(f),
                    Self::Seam(s) => f.write_str(s),
                }
            }
        }
        self.crossings()
            .map(Work::Crossing)
            .or_else(|| self.landscape.seam_work().map(Work::Seam))
            .or_else(|| {
                let falls = self.ruin.as_ref().is_some_and(ruin::Ruin::restless);
                (falls || self.walls_changed).then_some(Work::Seam("falling stones"))
            })
    }

    fn hibernate(&self) -> Option<Vec<u8>> {
        // Called between ticks; timers are relative to the last tick.
        let tick = self.tick;
        let snapshot = Snapshot {
            stands: self
                .fleet
                .as_ref()
                .map(|fleet| fleet.save(&self.players))
                .unwrap_or_default(),
            landscape: self.landscape.snapshot(),
            pools: self.runoff.packet().to_vec(),
            water_edges: self.runoff.counters(),
            water_pressure: self.runoff.pressure(),
            earth: if self.street.ruts_dirty {
                self.movement.cuts().pack()
            } else {
                self.earth.clone()
            },
            ruin: self.ruin.as_ref().map(ruin::Ruin::save),
            city_damage: self.city_damage.bytes().to_vec(),
            taxi_seeded: !self.buildings.is_empty(),
            parking: {
                let mut parked = self.movement.parking().clone();
                for p in self.players.values().filter(|p| !p.leaving) {
                    parked.put(p.state, p.locals);
                }
                if self.buildings.is_empty() && parked.0.is_empty() {
                    Vec::new()
                } else {
                    parked.pack()
                }
            },
            kills: self.kills,
            mobs: self
                .mobs
                .iter()
                .filter(|m| !m.guest)
                .map(|m| SavedMob {
                    id: m.id.get(),
                    x: m.x,
                    y: m.y,
                    underground: self.off_ground(m.x, m.y, m.support.z),
                    face: m.face,
                    hp: m.hp,
                    dead: m.state == MobState::Dead,
                    generation: m.generation,
                    respawn_in: m.respawn_at.saturating_sub(tick),
                    away: m
                        .away
                        .as_ref()
                        .map(|a| (a.lent.to().to_string(), a.lent.transfer())),
                })
                .collect(),
            parked: {
                // Connected players too, newest: a crash after this
                // snapshot brings them back here.
                let mut parked = self.parked.clone();
                for p in self.players.values().filter_map(|player| {
                    let mut pos = self.parked_of(player)?;
                    if player.state.drive != 0 {
                        let walk = self.movement.leave_vehicle(player.state)?;
                        pos.x = walk.x;
                        pos.y = walk.y;
                        pos.underground = self.off_ground(walk.x, walk.y, walk.z);
                    }
                    Some(pos)
                }) {
                    parked.retain(|q| q.principal != p.principal);
                    parked.push(p);
                }
                let excess = parked.len().saturating_sub(MAX_PARKED);
                parked.drain(..excess);
                parked
            },
            encounter: self.encounter.snapshot(),
        };
        serde_json::to_vec(&snapshot).ok()
    }

    fn on_restore(&mut self, ctx: &mut Ctx<'_, Self>, state: &[u8], _saved_version: &str) {
        let Ok(snapshot) = serde_json::from_slice::<Snapshot>(state) else {
            return;
        };
        if let Some(fleet) = &mut self.fleet {
            fleet.restore(self.room.seed, snapshot.stands);
        }
        self.landscape.restore(snapshot.landscape);
        if let Some(cuts) = rooms::earth::Excavation::unpack(&snapshot.earth) {
            self.movement.set_cuts(cuts);
            self.earth = snapshot.earth;
            self.runoff.restore_with_pressure(
                &mut self.movement,
                &snapshot.pools,
                &snapshot.water_edges,
                &snapshot.water_pressure,
                |p| self.landscape.regional_level(p),
            );
            self.refresh_ground(ctx);
        }
        self.city_damage = city::Damage::read(&snapshot.city_damage);
        self.movement.restore_parking(&snapshot.parking);
        self.city_changed = !self.buildings.is_empty() || !snapshot.parking.is_empty();
        if snapshot.ruin.as_ref().is_some_and(|r| !r.built.is_empty()) {
            self.ground_for_camps();
        }
        if let (Some(ruin), Some(saved)) = (&mut self.ruin, snapshot.ruin) {
            ruin.restore(saved);
            self.walls_told = std::array::from_fn(|side| ruin.wall(0, side).0);
        }
        self.settle_ruin(ctx);
        if !snapshot.taxi_seeded && !self.buildings.is_empty() && self.movement.start_taxi() {
            ctx.set_colliders(self.movement.colliders());
        }
        self.kills = snapshot.kills;
        self.restored = true;
        self.parked = snapshot.parked;
        let tick = ctx.tick();
        for saved in snapshot.mobs {
            let Some(m) = self.mobs.iter_mut().find(|m| m.id.get() == saved.id) else {
                continue;
            };
            m.generation = saved.generation;
            m.face = saved.face;
            if let Some((to, transfer)) = saved.away {
                // Still away: its visitor's next beat renews it, or it comes
                // back after the grace (a fresh one from now).
                m.state = MobState::Dead;
                m.hp = saved.hp.max(1);
                m.respawn_at = u64::MAX;
                m.away = Some(cross::Away {
                    lent: cross::LEASE.lend(to, transfer, tick),
                    at: (saved.x, saved.y),
                });
            } else if saved.dead {
                m.state = MobState::Dead;
                m.hp = 0;
                m.respawn_at = tick.saturating_add(saved.respawn_in);
            } else {
                // Back home-side where it stood, calm again. One in a building has lost
                // its way out of that.
                let ground = self.movement.ground();
                let at = [saved.x, saved.y];
                let z = standing_floor(ground, at, saved.underground).unwrap_or(0.);
                let inside = z > floor_from(ground, at, z) + 0.05;
                (m.x, m.y) = if inside { m.home } else { at.into() };
                m.contact = None;
                m.support.z = if inside {
                    floor_at(ground, m.x, m.y)
                } else {
                    z
                };
                m.hp = saved
                    .hp
                    .clamp(1, pack_hp(m.tier, mobpit_tiers::MAX_TIER, &self.pack));
                m.state = MobState::Return;
            }
        }
        if let Some(saved) = snapshot.encounter {
            self.encounter.restore(saved, &mut self.mobs);
        }
        self.refresh_mob_supports();
    }
}

impl Entity for Player {
    fn entity_id(&self) -> EntityId {
        self.id
    }
}

impl Project<PlayerView> for Player {
    fn view(&self) -> Option<PlayerView> {
        let (pet_status, pet_offset) = self.pet.pose(self.state);
        let [motor, attitude, course, boarding] = self.pilot.words();
        Some(PlayerView::project(
            self,
            PlayerViewRest {
                motor,
                instruments: if [attitude, course, boarding] == [0; 3] {
                    Vec::new()
                } else {
                    [attitude, course, boarding]
                        .into_iter()
                        .flat_map(u32::to_le_bytes)
                        .collect()
                },
                hp: self.hp.clamp(0, 255) as u8,
                swing: self.swing_anim,
                level: self.level.min(u32::from(u16::MAX)) as u16,
                dead: self.dead_until.is_some(),
                combat: u32::from_le_bytes([
                    self.shot_anim,
                    self.melee.combo,
                    self.melee.defense(),
                    0,
                ]),
                look: self.wardrobe.current.look,
                gear: self.wardrobe.current.gear,
                physique: self.wardrobe.current.physique,
                condition: self.condition.body(),
                wear: self.condition.visible(self.wardrobe.kit()),
                pet: self.pet.training.appearance(self.pet.bond.visible()),
                pet_status,
                pet_offset,
            },
        ))
    }
}

impl Entity for Mob {
    fn entity_id(&self) -> EntityId {
        self.id
    }
}

impl Project<MobView> for Mob {
    fn view(&self) -> Option<MobView> {
        if self.state == MobState::Dead {
            return None;
        }
        let max_hp = (max_hp(self.tier, self.difficulty) * i32::from(self.hp_pct) / 100).max(1);
        let tele = if self.state == MobState::Windup {
            255 - (u32::from(self.timer) * 255 / u32::from(WINDUP_TICKS))
        } else {
            0
        };
        Some(MobView::project(
            self,
            MobViewRest {
                hp: (self.hp.max(0) * 100 / max_hp).min(100) as u8,
                state: self.state as u8,
                tele: tele as u8,
                from: self
                    .visit
                    .as_ref()
                    .map_or(0, |v| u32::from(v.side) << 16 | (v.home_id & 0xffff)),
            },
        ))
    }
}

impl Entity for MobPit {
    fn entity_id(&self) -> EntityId {
        PIT_ENTITY
    }
}

impl Project<PitView> for MobPit {
    fn view(&self) -> Option<PitView> {
        let clamp16 = |n: usize| n.min(65_535) as u16;
        let [run, wave, left, wait, depth, spawns] = self.encounter.view(&self.mobs);
        Some(PitView::project(
            self,
            PitViewRest {
                epoch: self.landscape.second,
                earth: self.earth.clone(),
                pools: self.runoff.packet().to_vec(),
                crops: self.landscape.crops(),
                plantings: self.landscape.plantings(),
                strike: self.landscape.strike,
                cracks_lo: self.landscape.cracks as u32,
                cracks_hi: (self.landscape.cracks >> 32) as u32,
                woodland: self.landscape.woods.visible.clone(),
                fireline: self.landscape.woods.fireline().to_owned(),
                city_damage: self.city_damage.bytes().to_vec(),
                parking: self.movement.visible_parking(),
                street: self.street.packet(),
                cabins: seating::cabins(&self.players),
                ruin: clamp16(self.ruin.iter().flat_map(ruin::Ruin::parts).count()),
                built: clamp16(self.ruin.iter().flat_map(ruin::Ruin::camps).count()),
                airborne: self.landscape.airborne(),
                workshop: self.landscape.forge.encode(),
                pending: clamp16(self.pending.len()),
                committed: self.committed,
                backlog: clamp16(self.facts_queued),
                tick_ms: self.tick_ms,
                tick_max_ms: self.tick_max_ms,
                kills: self.kills,
                run: run as u8,
                wave: wave as u8,
                left: left as u8,
                wait: wait as u8,
                depth: depth as u8,
                spawns,
            },
        ))
    }
}

/// Room numbers for tests and tooling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PitStats {
    /// Facts emitted and not yet settled (incl. the host's backlog).
    pub pending: usize,
    /// Tick interval EMA (ms).
    pub tick_ms: f32,
    /// Longest tick interval of the last 30 ticks (ms).
    pub tick_max_ms: f32,
    /// Settlements received.
    pub committed: u32,
    /// Living mobs.
    pub mobs_alive: usize,
    /// Players.
    pub players: usize,
    /// Mobs killed in the room.
    pub kills: u32,
    /// The room came back from a snapshot.
    pub restored: bool,
}

impl MobPit {
    /// Everybody who stands in the room.
    fn bodies(&self) -> Vec<ruin::Body> {
        let players = self.players.iter();
        let players = players.filter(|(_, p)| p.dead_until.is_none() && !p.leaving);
        let players = players.map(|(&id, p)| ruin::Body {
            who: ruin::Who::Player(id),
            feet: [p.state.x, p.state.y, p.state.z],
            radius: PLAYER_BREADTH,
            height: PLAYER_HEIGHT,
        });
        let mobs = self.mobs.iter().enumerate();
        let mobs = mobs.filter(|(_, m)| m.state != MobState::Dead);
        let mobs = mobs.map(|(i, m)| ruin::Body {
            who: ruin::Who::Mob(i),
            feet: [m.x, m.y, m.support.z],
            radius: tier_stats(m.tier).3,
            height: mob_height(m.tier),
        });
        players.chain(mobs).collect()
    }

    /// Stones and beams fall, on whoever stands there.
    fn advance_ruin(&mut self, ctx: &mut Ctx<'_, Self>) {
        let bodies = match &self.ruin {
            Some(_) => self.bodies(),
            None => Vec::new(),
        };
        let Some(ruin) = &mut self.ruin else {
            self.settle_ruin(ctx);
            return;
        };
        for fall in ruin.advance(self.movement.ground(), &bodies) {
            match fall.on {
                ruin::Who::Player(id) => {
                    if let Some(p) = self.players.get_mut(&id) {
                        let hit = p.defend(fall.from, fall.damage);
                        if hit.damage > 0 || hit.blocked || hit.parried {
                            let sector =
                                game_sim::vesper::condition::Body::sector(p.face, fall.from);
                            self.hurt_player(ctx, id, hit.damage, sector);
                        }
                    }
                }
                ruin::Who::Mob(i) if self.mobs[i].state != MobState::Dead => {
                    self.hurt_mob(ctx, fall.by, i, fall.damage);
                }
                ruin::Who::Mob(_) => {}
            }
        }
        self.settle_ruin(ctx);
    }

    fn hit_city(&mut self, at: [f32; 3], force: u8) -> bool {
        let before = self.city_damage.clone();
        let hit = self.city_damage.strike(&self.buildings, at, force);
        // What is cracked already may take a hit and stay as it is.
        self.city_changed |= self.city_damage != before;
        hit
    }

    /// Publish the two systems together. A falling stone must never reset
    /// a breach across the street, nor a broken window rebuild a cottage.
    fn settle_ruin(&mut self, ctx: &mut Ctx<'_, Self>) {
        let changed = std::mem::take(&mut self.city_changed);
        let news = self.ruin.as_mut().and_then(ruin::Ruin::news);
        self.walls_changed |= news.is_some() && self.movement.fenced() != 0;
        self.tell_walls(ctx);
        if changed || news.is_some() {
            let mut report = news.unwrap_or_else(|| {
                self.ruin
                    .as_ref()
                    .map(ruin::Ruin::report)
                    .unwrap_or_default()
            });
            report.city = self.city_damage.bytes().to_vec();
            report.parking = self.movement.parking_bytes();
            self.movement.tell(&report);
            ctx.set_colliders(self.movement.colliders());
            self.refresh_supports(ctx.colliders());
        }
    }

    /// Whatever anybody stood on may be gone.
    fn refresh_supports(&mut self, solids: &Colliders) {
        for mob in &mut self.mobs {
            mob.contact = None;
        }
        self.refresh_mob_supports();
        self.refresh_companion_supports(solids);
    }

    fn refresh_mob_supports(&mut self) {
        for mob in self.mobs.iter_mut().filter(|m| m.state != MobState::Dead) {
            mob.refresh_support(&self.landscape, self.movement.ground());
        }
    }

    /// Current numbers.
    /// The content pack the room runs.
    pub fn pack(&self) -> &ContentPack {
        &self.pack
    }

    pub fn stats(&self) -> PitStats {
        PitStats {
            pending: self.pending.len(),
            tick_ms: self.tick_ms,
            tick_max_ms: self.tick_max_ms,
            committed: self.committed,
            mobs_alive: self
                .mobs
                .iter()
                .filter(|m| m.state != MobState::Dead)
                .count(),
            players: self.players.len(),
            kills: self.kills,
            restored: self.restored,
        }
    }

    /// Mob positions `(id, x, y, alive)` (tests and bots).
    /// Test hook: put a player at room-local `(x, y)`, on the ground, still.
    #[doc(hidden)]
    pub fn place_player(&mut self, player: PlayerId, x: f32, y: f32) {
        let z = floor_at(self.movement.ground(), x, y);
        if let Some(p) = self.players.get_mut(&player) {
            p.state = MoveState {
                x,
                y,
                z,
                ..MoveState::default()
            };
        }
    }

    /// Test hook: set a living player's hit points (one blow kills at 1).
    #[doc(hidden)]
    pub fn set_player_hp(&mut self, player: PlayerId, hp: i32) {
        if let Some(p) = self.players.get_mut(&player) {
            if p.dead_until.is_none() {
                p.hp = hp;
            }
        }
    }

    /// Test hook: move mob `id` (and its home) to room-local `(x, y)`.
    #[doc(hidden)]
    pub fn place_mob(&mut self, id: u32, x: f32, y: f32) {
        if let Some(m) = self.mobs.get_mut(id as usize - 1) {
            (m.x, m.y) = (x, y);
            m.home = (x, y);
            m.wander = (x, y);
            m.refresh_support(&self.landscape, self.movement.ground());
        }
    }

    /// Test hook: each mob's tier.
    #[doc(hidden)]
    pub fn mob_tiers(&self) -> Vec<(u32, u8)> {
        self.mobs.iter().map(|m| (m.id.get(), m.tier)).collect()
    }

    pub fn mob_positions(&self) -> Vec<(u32, f32, f32, bool)> {
        self.mobs
            .iter()
            .map(|m| (m.id.get(), m.x, m.y, m.state != MobState::Dead))
            .collect()
    }

    /// A player's position (tests and bots).
    pub fn player_position(&self, player: PlayerId) -> Option<(f32, f32)> {
        self.players.get(&player).map(|p| (p.state.x, p.state.y))
    }

    /// A player's predicted state and hit points (tests and bots).
    pub fn player_state(&self, player: PlayerId) -> Option<(MoveState, i32)> {
        self.players.get(&player).map(|p| (p.state, p.hp))
    }

    /// A player's public replica (tests and bots).
    #[doc(hidden)]
    pub fn player_view(&self, player: PlayerId) -> Option<PlayerView> {
        self.players.get(&player)?.view()
    }

    /// Mobs winding up a slam: `(id, x, y, ticks left)` (tests and bots).
    pub fn mob_windups(&self) -> Vec<(u32, f32, f32, u16)> {
        self.mobs
            .iter()
            .filter(|m| m.state == MobState::Windup)
            .map(|m| (m.id.get(), m.x, m.y, m.timer))
            .collect()
    }
}

/// Bot payload: the direction as a move plus attack always held.
pub fn encode_bot_input(dir: [f32; 2]) -> Vec<u8> {
    let axis = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8;
    PitInput {
        mx: axis(dir[0]),
        my: axis(dir[1]),
        buttons: PitInput::ATTACK,
        ..PitInput::default()
    }
    .to_payload()
}
