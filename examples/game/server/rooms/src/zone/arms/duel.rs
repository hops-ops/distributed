//! A match on Fathom Yard. Two players who each asked for one fight rounds
//! to three; or more, up to the room's limit, in two teams or every fighter
//! for themselves (ARMS-REQ-020). Only here does one player's round wound
//! another, and the harm belongs to the match: nobody carries it out through
//! the gate.
//!
//! The first to ask chooses the kind of match and later askers join it; teams
//! fill alternately in joining order; a forming match starts when at least
//! two have joined and its count runs out; nobody joins a match under way. A
//! team round ends when one team is all down, or on the clock by the teams'
//! total health; a free-for-all round goes to the last standing, or on the
//! clock to the healthiest. A level clock is a round to nobody, fought again
//! under the same number. A fallen fighter waits out the round. Teammates cannot wound each other. A fighter who leaves a
//! duel concedes it; one who leaves a larger match is out of it, and a match
//! left with one side standing goes to that side.
use super::*;
use rooms::arms::yard;

/// Rounds a side must take to win the match.
pub const TO_WIN: u8 = 3;
const HEALTH: u8 = 100;
const READY_MS: u64 = 3500;
const ROUND_MS: u64 = 3200;
const OVER_MS: u64 = 7000;
/// A forming match starts this long after its second fighter joins.
pub const FORM_MS: u64 = 10_000;
/// A round nobody finishes is called on health when this runs out.
pub const LIMIT_MS: u64 = 90_000;
/// Unharmed this long, a fighter recovers a point every `MEND_MS`.
const REST_MS: u64 = 4500;
const MEND_MS: u64 = 45;
/// Past the wall by this much, a fighter has walked out on the match.
const LEASH: f32 = 14.;

pub const WAITING: u8 = 0;
pub const READY: u8 = 1;
pub const LIVE: u8 = 2;
pub const ROUND: u8 = 3;
pub const OVER: u8 = 4;
/// Nobody is waiting and nothing is being fought.
pub const CLOSED: u8 = 5;

/// One on one, as the first duel was.
pub const DUEL: u8 = 0;
/// Two teams, filled alternately in joining order.
pub const TEAMS: u8 = 1;
/// Every fighter for themselves.
pub const FREE: u8 = 2;

/// What a traveller may ask of the ground (`[4, wish]`): leave whatever they
/// asked for or fight in, ask for a duel or join what is forming, draw for
/// practice, form a team match, form a free-for-all.
pub const LEAVE: u8 = 0;
pub const ASK: u8 = 1;
pub const PRACTISE: u8 = 2;
pub const FORM_TEAMS: u8 = 3;
pub const FORM_FREE: u8 = 4;

/// Bounded by the yard's sixteen starts.
pub const MATCH_LIMIT: u8 = 16;
/// No match is ever larger than the yard has starts for: sixteen
/// free-for-all starts 9 m apart, and eight at each end for teams.
pub const MOST: u8 = {
    let free = yard::FREE_STARTS;
    let teams = 2 * yard::TEAM_STARTS;
    (if free < teams { free } else { teams }) as u8
};
/// Why an ask was refused, as the one who asked is told.
pub const FULL: u8 = 1;
pub const UNDER_WAY: u8 = 2;
pub const UNFIT: u8 = 3;
pub const LATE: u8 = 4;

struct Bout {
    mode: u8,
    /// The fighters in joining order, and for each its side, its start at
    /// that side and its entity and name, kept for the summary after it leaves.
    fighters: Vec<PlayerId>,
    side: Vec<u8>,
    mark: Vec<u8>,
    entity: Vec<u32>,
    name: Vec<String>,
    health: Vec<u8>,
    /// When each fighter was last hit, and last mended.
    hurt: Vec<u64>,
    /// Out of the match: walked out, disconnected or left the room.
    gone: Vec<bool>,
    /// Rounds taken by each side.
    score: Vec<u8>,
    round: u8,
    phase: u8,
    until: u64,
    /// The side that took the last round; the number of sides before any, or for a round nobody took.
    took: u8,
    /// When the round now live went live: what a grenade belongs to (ARMS-REQ-014).
    live_since: u64,
}

impl Bout {
    fn new(mode: u8, roster: &[(PlayerId, u32, String)], now: u64) -> Self {
        let n = roster.len();
        let (side, mark): (Vec<u8>, Vec<u8>) = (0..n)
            .map(|i| match mode {
                FREE => (i as u8, i as u8),
                // Teams fill alternately in joining order; a duel is two sides of one.
                _ => ((i % 2) as u8, (i / 2) as u8),
            })
            .unzip();
        let sides = if mode == FREE { n } else { 2 };
        Self {
            mode,
            fighters: roster.iter().map(|r| r.0).collect(),
            side,
            mark,
            entity: roster.iter().map(|r| r.1).collect(),
            name: roster.iter().map(|r| r.2.clone()).collect(),
            health: vec![HEALTH; n],
            hurt: vec![now; n],
            gone: vec![false; n],
            score: vec![0; sides],
            round: 1,
            phase: READY,
            until: now + READY_MS,
            took: sides as u8,
            live_since: 0,
        }
    }

    fn sides(&self) -> u8 {
        self.score.len() as u8
    }

    fn index(&self, player: PlayerId) -> Option<usize> {
        self.fighters
            .iter()
            .position(|&f| f == player)
            .filter(|&i| !self.gone[i])
    }

    fn standing(&self, i: usize) -> bool {
        !self.gone[i] && self.health[i] > 0
    }

    /// Each side's health, counting only who still stands in the match.
    fn totals(&self) -> Vec<u32> {
        let mut totals = vec![0u32; self.score.len()];
        for i in (0..self.fighters.len()).filter(|&i| !self.gone[i]) {
            totals[usize::from(self.side[i])] += u32::from(self.health[i]);
        }
        totals
    }

    /// Sides with somebody standing, or with somebody still in the match.
    fn left(&self, standing: bool) -> Vec<u8> {
        let mut sides: Vec<u8> = (0..self.fighters.len())
            .filter(|&i| {
                if standing {
                    self.standing(i)
                } else {
                    !self.gone[i]
                }
            })
            .map(|i| self.side[i])
            .collect();
        sides.sort_unstable();
        sides.dedup();
        sides
    }

    /// `side` takes the round (or nobody, at `sides()`), and perhaps the match.
    fn take(&mut self, side: u8, now: u64) {
        self.took = side;
        if let Some(score) = self.score.get_mut(usize::from(side)) {
            *score += 1;
        }
        (self.phase, self.until) = if self.score.contains(&TO_WIN) {
            (OVER, now + OVER_MS)
        } else {
            (ROUND, now + ROUND_MS)
        };
    }

    /// A live round with one side or none left standing is over.
    fn settle(&mut self, now: u64) {
        if self.phase != LIVE {
            return;
        }
        match self.left(true)[..] {
            [] => self.take(self.sides(), now),
            [side] => self.take(side, now),
            _ => {}
        }
    }

    /// Time on a live round: whichever side is in better shape takes it. Level, nobody does.
    fn call_time(&mut self, now: u64) {
        let totals = self.totals();
        let best = totals.iter().copied().max().unwrap_or(0);
        let side = match totals.iter().filter(|&&t| t == best).count() {
            1 => totals.iter().position(|&t| t == best).unwrap() as u8,
            _ => self.sides(),
        };
        self.take(side, now);
    }

    /// A match left with one side or none in it ends; the side still there takes it.
    fn concede(&mut self, now: u64) -> bool {
        if self.phase == OVER {
            return false;
        }
        let side = match self.left(false)[..] {
            [] => self.sides(),
            [side] => side,
            _ => return false,
        };
        if let Some(score) = self.score.get_mut(usize::from(side)) {
            *score = TO_WIN;
        }
        self.took = side;
        (self.phase, self.until) = (OVER, now + OVER_MS);
        true
    }

    /// Where the `i`th fighter starts a round.
    fn start(&self, i: usize) -> ([f32; 3], f32) {
        let (side, mark) = (usize::from(self.side[i]), usize::from(self.mark[i]));
        match self.mode {
            TEAMS => yard::team_start(side, mark),
            FREE => yard::free_start(mark),
            _ => yard::start(side),
        }
    }
}

/// A team match or free-for-all gathering its fighters.
struct Forming {
    mode: u8,
    roster: Vec<PlayerId>,
    /// When the count runs out, once two have joined.
    until: Option<u64>,
}

/// One fighter as everyone in the room is told: who, which side, health
/// this round (0 down) and whether they are out of the match.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, GameRecord)]
pub struct MatchFighter {
    pub entity: u32,
    pub side: u8,
    pub health: u8,
    pub gone: bool,
    /// Accepted slots, grenade mix and both part codes (Loadout::word).
    pub kit: u32,
}

pub struct Ground {
    waiting: Option<PlayerId>,
    pair: Option<[PlayerId; 2]>,
    forming: Option<Forming>,
    quit: Vec<PlayerId>,
    bout: Option<Bout>,
    changed: bool,
    /// The roster changed (or somebody arrived): names go with the next word.
    roster: bool,
    /// Sides to stand at their marks before the next tick's movement.
    place: bool,
    fell: Vec<(PlayerId, [f32; 2])>,
    /// Asks refused since the last step, and why, for the asker alone.
    refused: Vec<(PlayerId, u8)>,
    /// Travellers starting a practice round, who draw ammunition for it.
    drill: Vec<PlayerId>,
    /// The most fighters a match admits: fixed when the room starts.
    limit: u8,
}

impl Default for Ground {
    fn default() -> Self {
        Self::with_limit(MATCH_LIMIT)
    }
}

impl Ground {
    pub fn with_limit(limit: u8) -> Self {
        Self {
            waiting: None,
            pair: None,
            forming: None,
            quit: Vec::new(),
            bout: None,
            changed: false,
            roster: false,
            place: false,
            fell: Vec::new(),
            refused: Vec::new(),
            drill: Vec::new(),

            limit: limit.clamp(2, MOST),
        }
    }

    #[cfg(test)]
    pub fn limit(&self) -> u8 {
        self.limit
    }

    /// In a match, down or standing, until out of it.
    pub fn fighting(&self, player: PlayerId) -> bool {
        self.bout
            .as_ref()
            .is_some_and(|b| b.index(player).is_some())
    }

    pub fn competing(&self, player: PlayerId) -> bool {
        self.bout
            .as_ref()
            .is_some_and(|b| b.phase != OVER && b.index(player).is_some())
    }

    /// An exact draw repeats round one. Once play has started even that
    /// repeat's countdown keeps the original pair.
    fn locked(&self, player: PlayerId) -> bool {
        self.bout.as_ref().is_some_and(|b| {
            b.index(player).is_some() && b.phase != OVER && (b.phase != READY || b.live_since != 0)
        })
    }

    pub(super) fn selection(&mut self, id: PlayerId, cmd: Command) -> Option<Loadout> {
        if self.locked(id) {
            self.refused.push((id, LATE));
            return None;
        }
        let choice = Loadout::read(cmd);
        if choice.is_none() {
            self.refused.push((id, UNFIT));
        }
        choice
    }

    /// A fighter whose round is not live, or who is down in it: at the count,
    /// between rounds, with the board up, or waiting out the round. Their weapon fires nothing.
    pub fn holding(&self, player: PlayerId) -> bool {
        self.bout.as_ref().is_some_and(|b| {
            b.index(player)
                .is_some_and(|i| b.phase != LIVE || b.health[i] == 0)
        })
    }

    /// Each may wound the other: both stand in the live round of one match, on different sides.
    pub fn opposed(&self, a: PlayerId, b: PlayerId) -> bool {
        a != b
            && self.bout.as_ref().is_some_and(|m| {
                m.phase == LIVE
                    && match (m.index(a), m.index(b)) {
                        (Some(i), Some(j)) => {
                            m.side[i] != m.side[j] && m.health[i] > 0 && m.health[j] > 0
                        }
                        _ => false,
                    }
            })
    }

    /// Both stand in the live round of one match, on the same side: a teammate's
    /// body stops or slows a round as any body does, and is never wounded by it.
    pub fn teammates(&self, a: PlayerId, b: PlayerId) -> bool {
        a != b
            && self.bout.as_ref().is_some_and(|m| {
                m.phase == LIVE
                    && match (m.index(a), m.index(b)) {
                        (Some(i), Some(j)) => {
                            m.side[i] == m.side[j] && m.health[i] > 0 && m.health[j] > 0
                        }
                        _ => false,
                    }
            })
    }

    pub(in crate::zone) fn ask(&mut self, player: PlayerId, wish: u8, near: bool) {
        match wish {
            LEAVE => self.leave(player),
            // Practice is the traveller's own affair. The room only fills the pouches for each round of it.
            PRACTISE if near => {
                self.drill.push(player);
                return;
            }
            ASK | FORM_TEAMS | FORM_FREE if near => {
                // A finished match can be asked for again before its board comes down; nobody joins one under way.
                let under_way =
                    self.bout.as_ref().is_some_and(|b| b.phase != OVER) || self.pair.is_some();
                if under_way {
                    if !self.fighting(player) && self.pair.is_none_or(|p| !p.contains(&player)) {
                        self.refused.push((player, UNDER_WAY));
                    }
                    return;
                }
                if let Some(forming) = &mut self.forming {
                    // Whatever they asked for, a later asker joins what the first chose.
                    if forming.roster.contains(&player) {
                        return;
                    }
                    if forming.roster.len() >= usize::from(self.limit) {
                        self.refused.push((player, FULL));
                        return;
                    }
                    forming.roster.push(player);
                } else {
                    match (self.waiting, wish) {
                        (Some(other), _) if other != player => {
                            self.pair = Some([other, player]);
                            self.waiting = None;
                        }
                        (Some(_), _) => return,
                        (None, ASK) => self.waiting = Some(player),
                        (None, _) => {
                            let mode = if wish == FORM_TEAMS { TEAMS } else { FREE };
                            self.forming = Some(Forming {
                                mode,
                                roster: vec![player],
                                until: None,
                            });
                        }
                    }
                }
                self.roster = true;
            }
            _ => return,
        }
        self.changed = true;
    }

    pub(in crate::zone) fn leave(&mut self, player: PlayerId) {
        if self.waiting == Some(player) {
            self.waiting = None;
            self.changed = true;
            self.roster = true;
        }
        if self.pair.is_some_and(|p| p.contains(&player)) {
            self.pair = None;
            self.changed = true;
            self.roster = true;
        }
        if let Some(forming) = &mut self.forming {
            if forming.roster.contains(&player) {
                forming.roster.retain(|&p| p != player);
                if forming.roster.is_empty() {
                    self.forming = None;
                }
                self.changed = true;
                self.roster = true;
            }
        }
        if self.fighting(player) {
            self.quit.push(player);
        }
    }

    /// The live round `player` fights in, named by when it went live; None
    /// outside a match or between its rounds. A grenade belongs to the round
    /// it was pinned in and is gone when that round ends (ARMS-REQ-014).
    pub fn round_of(&self, player: PlayerId) -> Option<u64> {
        self.bout
            .as_ref()
            .filter(|b| b.phase == LIVE && b.index(player).is_some())
            .map(|b| b.live_since)
    }

    /// A blast by `thrower` may wound `target`: in the live round of one match,
    /// the target standing and either on another side or the thrower itself. The
    /// thrower need not stand: a grenade outlives the hand that threw it.
    pub fn blasted(&self, thrower: PlayerId, target: PlayerId) -> bool {
        self.bout.as_ref().is_some_and(|m| {
            m.phase == LIVE
                && match (m.index(thrower), m.index(target)) {
                    (Some(i), Some(j)) => m.health[j] > 0 && (i == j || m.side[i] != m.side[j]),
                    _ => false,
                }
        })
    }

    /// Points a blast takes from `target`, and whether that put them down.
    pub(in crate::zone) fn blast(
        &mut self,
        thrower: PlayerId,
        target: PlayerId,
        points: u8,
        now: u64,
        push: [f32; 2],
    ) -> (u8, bool) {
        if !self.blasted(thrower, target) {
            return (0, false);
        }
        self.hurt(target, points, now, push)
    }

    /// Points taken from `target` and whether that put them down.
    pub(in crate::zone) fn wound(
        &mut self,
        shooter: PlayerId,
        target: PlayerId,
        points: u8,
        now: u64,
        push: [f32; 2],
    ) -> (u8, bool) {
        if !self.opposed(shooter, target) {
            return (0, false);
        }
        self.hurt(target, points, now, push)
    }

    fn hurt(&mut self, target: PlayerId, points: u8, now: u64, push: [f32; 2]) -> (u8, bool) {
        let bout = self.bout.as_mut().unwrap();
        let i = bout.index(target).unwrap();
        let taken = points.min(bout.health[i]);
        bout.health[i] -= taken;
        bout.hurt[i] = now;
        self.changed = true;
        let down = bout.health[i] == 0;
        if down {
            self.fell.push((target, push));
            bout.settle(now);
        }
        (taken, down)
    }
}

impl MobPit {
    pub(in crate::zone) fn step_duel(&mut self, ctx: &mut Ctx<'_, Self>, now: u64) {
        if self.room.room != yard::ROOM {
            return;
        }
        let here = |players: &BTreeMap<PlayerId, Player>, id: PlayerId, margin: f32| {
            players
                .get(&id)
                .is_some_and(|p| !p.leaving && yard::inside(p.state.x, p.state.y, margin))
                && ctx.player(id).is_some_and(|s| s.connected)
        };
        let Some(ground) = self.practice.duel.as_deref_mut() else {
            return;
        };
        if ground.waiting.is_some_and(|w| !here(&self.players, w, 40.)) {
            ground.waiting = None;
            ground.changed = true;
            ground.roster = true;
        }
        let roster = |players: &BTreeMap<PlayerId, Player>,
                      ids: &[PlayerId]|
         -> Vec<(PlayerId, u32, String)> {
            ids.iter()
                .map(|&id| {
                    players
                        .get(&id)
                        .map_or((id, 0, String::new()), |p| (id, p.id.0, p.name.clone()))
                })
                .collect()
        };
        if let Some(pair) = ground.pair.take() {
            if pair.iter().all(|&id| here(&self.players, id, 40.)) {
                ground.bout = Some(Bout::new(DUEL, &roster(&self.players, &pair), now));
                ground.place = true;
            }
            ground.changed = true;
            ground.roster = true;
        }
        if let Some(forming) = &mut ground.forming {
            let before = forming.roster.len();
            forming.roster.retain(|&id| here(&self.players, id, 40.));
            if forming.roster.len() != before {
                ground.changed = true;
                ground.roster = true;
            }
            match (forming.roster.len(), forming.until) {
                (0, _) => ground.forming = None,
                (1, Some(_)) => forming.until = None,
                (2.., None) => {
                    forming.until = Some(now + FORM_MS);
                    ground.changed = true;
                }
                (2.., Some(until)) if now >= until => {
                    let forming = ground.forming.take().unwrap();
                    ground.bout = Some(Bout::new(
                        forming.mode,
                        &roster(&self.players, &forming.roster),
                        now,
                    ));
                    ground.place = true;
                    ground.changed = true;
                    ground.roster = true;
                }
                _ => {}
            }
        }
        // The yard is the armoury, and so is its range (ARMS-REQ-025). Coming in through the gate or onto
        // the lane fills every pouch once, and each practice round fills them again. A match looks after its own.
        for id in std::mem::take(&mut ground.drill) {
            if !ground.fighting(id) {
                if let Some(p) = self.players.get_mut(&id) {
                    p.hands.refill();
                }
            }
        }
        for (id, push) in std::mem::take(&mut ground.fell) {
            if let Some(p) = self.players.get_mut(&id) {
                [p.state.vx, p.state.vy] = push;
            }
        }
        let mut closing = false;
        if let Some(bout) = &mut ground.bout {
            // The fighters may have asked from the gate. The leash holds once they stand at the marks.
            let margin = if ground.place { 40. } else { LEASH };
            let gone: Vec<usize> = (0..bout.fighters.len())
                .filter(|&i| !bout.gone[i])
                .filter(|&i| {
                    ground.quit.contains(&bout.fighters[i])
                        || !here(&self.players, bout.fighters[i], margin)
                })
                .collect();
            if !gone.is_empty() && bout.phase != OVER {
                if bout.mode == DUEL {
                    // Walking out concedes the match.
                    let side = usize::from(bout.side[gone[0]]);
                    bout.score[1 - side] = TO_WIN;
                    bout.took = 1 - side as u8;
                    (bout.phase, bout.until) = (OVER, now + OVER_MS);
                } else {
                    // Out of a larger match, which goes on without them while two sides are left in it.
                    for &i in &gone {
                        (bout.gone[i], bout.health[i]) = (true, 0);
                    }
                    if !bout.concede(now) {
                        bout.settle(now);
                    }
                    ground.roster = true;
                }
                ground.changed = true;
            }
            match bout.phase {
                READY if now >= bout.until => {
                    (bout.phase, bout.until, bout.live_since) = (LIVE, now + LIMIT_MS, now);
                    bout.hurt.fill(now);
                    ground.changed = true;
                }
                LIVE if now >= bout.until => {
                    bout.call_time(now);
                    ground.changed = true;
                }
                LIVE => {
                    for i in 0..bout.fighters.len() {
                        if bout.standing(i)
                            && bout.health[i] < HEALTH
                            && now >= bout.hurt[i] + REST_MS + MEND_MS
                        {
                            bout.health[i] += 1;
                            bout.hurt[i] += MEND_MS;
                            // Whole tens are enough for the bar to follow.
                            ground.changed |= bout.health[i] % 10 == 0;
                        }
                    }
                }
                ROUND if now >= bout.until => {
                    // A drawn round is fought again under the same number.
                    bout.round += u8::from(bout.took < bout.sides());
                    for i in 0..bout.fighters.len() {
                        bout.health[i] = if bout.gone[i] { 0 } else { HEALTH };
                    }
                    (bout.phase, bout.until) = (READY, now + READY_MS);
                    ground.place = true;
                    ground.changed = true;
                }
                OVER if now >= bout.until => closing = true,
                _ => {}
            }
            // Nobody leaves the mark during the count: a body that strays is put back.
            for i in (0..bout.fighters.len()).filter(|&i| !bout.gone[i]) {
                let Some(p) = self.players.get_mut(&bout.fighters[i]) else {
                    continue;
                };
                let ([x, y, z], face) = bout.start(i);
                let strayed = (p.state.x - x).hypot(p.state.y - y) > 0.05;
                if !ground.place && !(bout.phase == READY && strayed) {
                    continue;
                }
                p.state = MoveState {
                    x,
                    y,
                    z,
                    ..MoveState::default()
                };
                if ground.place {
                    p.face = face;
                    p.hands.prepare(p.match_kit);
                }
            }
        }
        ground.place = false;
        ground.quit.clear();
        // Somebody refused hears why, and only they do.
        for (player, reason) in std::mem::take(&mut ground.refused) {
            ctx.send(
                player,
                &PitEvent::MatchRefused {
                    reason,
                    limit: ground.limit,
                },
            );
        }
        if closing {
            ground.bout = None;
            ground.changed = true;
            ground.roster = true;
        }
        if !std::mem::take(&mut ground.changed) {
            return;
        }
        let named = std::mem::take(&mut ground.roster);
        let entity = |id: PlayerId| {
            self.players
                .get(&id)
                .map_or((0, String::new()), |p| (p.id.0, p.name.clone()))
        };
        let kit = |id: PlayerId| self.players.get(&id).map_or(0, |p| p.match_kit.word());
        let limit = ground.limit;
        let event = match (&ground.bout, &ground.forming, ground.waiting) {
            (Some(b), ..) => PitEvent::Duel {
                phase: b.phase,
                round: b.round,
                mode: b.mode,
                fighters: (0..b.fighters.len())
                    .map(|i| MatchFighter {
                        entity: b.entity[i],
                        side: b.side[i],
                        health: b.health[i],
                        gone: b.gone[i],
                        kit: kit(b.fighters[i]),
                    })
                    .collect(),
                names: if named { b.name.clone() } else { Vec::new() },
                score: b.score.clone(),
                took: b.took,
                ms: b.until.saturating_sub(now) as u32,
                limit,
            },
            (None, Some(f), _) => {
                let (fighters, names): (Vec<_>, Vec<_>) = f
                    .roster
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| {
                        let (entity, name) = entity(id);
                        let side = if f.mode == FREE {
                            i as u8
                        } else {
                            (i % 2) as u8
                        };
                        (
                            MatchFighter {
                                entity,
                                side,
                                health: HEALTH,
                                gone: false,
                                kit: kit(id),
                            },
                            name,
                        )
                    })
                    .unzip();
                PitEvent::Duel {
                    phase: WAITING,
                    round: 0,
                    mode: f.mode,
                    fighters,
                    names: if named { names } else { Vec::new() },
                    score: Vec::new(),
                    took: 0,
                    ms: f.until.map_or(0, |u| u.saturating_sub(now) as u32),
                    limit,
                }
            }
            (None, None, Some(w)) => {
                let (entity, name) = entity(w);
                PitEvent::Duel {
                    phase: WAITING,
                    round: 0,
                    mode: DUEL,
                    fighters: vec![MatchFighter {
                        entity,
                        side: 0,
                        health: HEALTH,
                        gone: false,
                        kit: kit(w),
                    }],
                    names: vec![name],
                    score: Vec::new(),
                    took: 0,
                    ms: 0,
                    limit,
                }
            }
            (None, None, None) => PitEvent::Duel {
                phase: CLOSED,
                round: 0,
                mode: DUEL,
                fighters: Vec::new(),
                names: Vec::new(),
                score: Vec::new(),
                took: 0,
                ms: 0,
                limit,
            },
        };
        ctx.broadcast(&event);
    }

    /// The state of the ground for somebody who has just arrived.
    pub(in crate::zone) fn greet_duel(&mut self) {
        let Some(g) = self.practice.duel.as_deref_mut() else {
            return;
        };
        if self.room.room == yard::ROOM
            && (g.bout.is_some() || g.waiting.is_some() || g.forming.is_some())
        {
            g.changed = true;
            g.roster = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> Ground {
        let mut g = Ground::default();
        g.ask(PlayerId(1), 1, true);
        g.ask(PlayerId(1), 1, true);
        assert!(g.pair.is_none() && g.waiting == Some(PlayerId(1)));
        g.ask(PlayerId(3), 1, false);
        assert!(g.pair.is_none());
        g.ask(PlayerId(2), 1, true);
        let pair = g.pair.take().unwrap();
        assert_eq!(pair, [PlayerId(1), PlayerId(2)]);
        g.bout = Some(fought(DUEL, &pair));
        g
    }

    /// A bout of these fighters, live from time 0.
    fn fought(mode: u8, ids: &[PlayerId]) -> Bout {
        let roster: Vec<_> = ids
            .iter()
            .map(|&id| (id, id.0, format!("f{}", id.0)))
            .collect();
        let mut bout = Bout::new(mode, &roster, 0);
        (bout.phase, bout.until) = (LIVE, 0);
        bout
    }

    #[test]
    fn loadout_edits_stop_after_the_first_count_even_on_a_draw() {
        let mut g = live();
        let p = PlayerId(1);
        let ask = Command {
            slot: 3,
            word: 15,
            ..Command::default()
        };
        for (phase, started, accepted) in [
            (READY, 0, true),
            (LIVE, 10, false),
            (ROUND, 10, false),
            (READY, 10, false),
            (OVER, 10, true),
        ] {
            let b = g.bout.as_mut().unwrap();
            (b.phase, b.live_since) = (phase, started);
            assert_eq!(g.selection(p, ask).is_some(), accepted);
            assert_eq!(g.competing(p), phase != OVER);
            assert!(g.selection(PlayerId(71), ask).is_some());
        }
        assert_eq!(g.refused, vec![(p, LATE); 3]);
    }

    #[test]
    fn only_the_two_sides_of_a_live_round_can_wound_each_other() {
        let mut g = live();
        assert!(g.opposed(PlayerId(1), PlayerId(2)) && g.opposed(PlayerId(2), PlayerId(1)));
        assert!(!g.opposed(PlayerId(1), PlayerId(1)) && !g.opposed(PlayerId(1), PlayerId(3)));
        assert_eq!(
            g.wound(PlayerId(3), PlayerId(2), 50, 10, [0.; 2]),
            (0, false)
        );
        assert_eq!(
            g.wound(PlayerId(1), PlayerId(2), 60, 10, [0.; 2]),
            (60, false)
        );
        g.bout.as_mut().unwrap().phase = READY;
        assert_eq!(
            g.wound(PlayerId(1), PlayerId(2), 60, 20, [0.; 2]),
            (0, false)
        );
        g.bout.as_mut().unwrap().phase = LIVE;
        assert_eq!(
            g.wound(PlayerId(1), PlayerId(2), 60, 30, [0.; 2]),
            (40, true)
        );
        let b = g.bout.as_ref().unwrap();
        assert_eq!(
            (&b.score[..], b.phase, b.took, b.until),
            (&[1, 0][..], ROUND, 0, 30 + ROUND_MS)
        );
        assert_eq!(g.fell.first().map(|f| f.0), Some(PlayerId(2)));
        // The round is over: nothing more lands until the next one is live.
        assert_eq!(
            g.wound(PlayerId(2), PlayerId(1), 60, 40, [0.; 2]),
            (0, false)
        );
    }

    #[test]
    fn a_blast_wounds_its_thrower_and_opponents_never_a_teammate() {
        let ids = [PlayerId(1), PlayerId(2), PlayerId(3), PlayerId(4)];
        let mut g = Ground {
            bout: Some(fought(TEAMS, &ids)),
            ..Ground::default()
        };
        // 1 and 3 are one side, 2 and 4 the other.
        assert!(g.blasted(PlayerId(1), PlayerId(1)) && g.blasted(PlayerId(1), PlayerId(2)));
        assert!(!g.blasted(PlayerId(1), PlayerId(3)), "a teammate");
        assert!(!g.blasted(PlayerId(1), PlayerId(9)), "an onlooker");
        assert_eq!(
            g.blast(PlayerId(1), PlayerId(3), 80, 5, [0.; 2]),
            (0, false)
        );
        assert_eq!(
            g.blast(PlayerId(1), PlayerId(1), 30, 5, [0.; 2]),
            (30, false),
            "its thrower"
        );
        // A fallen thrower's grenade still wounds; a fallen fighter is never wounded again.
        assert_eq!(
            g.blast(PlayerId(2), PlayerId(1), 100, 6, [0.; 2]),
            (70, true)
        );
        assert!(g.blasted(PlayerId(1), PlayerId(4)) && !g.blasted(PlayerId(2), PlayerId(1)));
        let round = g.round_of(PlayerId(3));
        assert!(round.is_some() && g.round_of(PlayerId(9)).is_none());
        g.bout.as_mut().unwrap().phase = ROUND;
        assert!(
            g.round_of(PlayerId(3)).is_none() && !g.blasted(PlayerId(3), PlayerId(2)),
            "between rounds, nothing"
        );
    }

    #[test]
    fn a_fighter_holds_fire_outside_the_live_round() {
        let mut g = live();
        assert!(!g.holding(PlayerId(1)) && !g.holding(PlayerId(3)));
        for phase in [READY, ROUND, OVER] {
            g.bout.as_mut().unwrap().phase = phase;
            assert!(
                g.holding(PlayerId(1)) && g.holding(PlayerId(2)),
                "phase {phase}"
            );
            assert!(!g.holding(PlayerId(3)), "an onlooker is not in the match");
        }
    }

    #[test]
    fn time_goes_to_the_healthier_side_and_a_level_round_to_nobody() {
        let mut g = live();
        g.bout.as_mut().unwrap().call_time(LIMIT_MS);
        let b = g.bout.as_ref().unwrap();
        assert_eq!(
            (&b.score[..], b.phase, b.took),
            (&[0, 0][..], ROUND, 2),
            "level: no point"
        );
        g.bout.as_mut().unwrap().phase = LIVE;
        assert_eq!(
            g.wound(PlayerId(2), PlayerId(1), 30, 5, [0.; 2]),
            (30, false)
        );
        g.bout.as_mut().unwrap().call_time(LIMIT_MS);
        let b = g.bout.as_ref().unwrap();
        assert_eq!(
            (&b.score[..], b.phase, b.took, b.until),
            (&[0, 1][..], ROUND, 1, LIMIT_MS + ROUND_MS)
        );
        // A finished match can be asked for again, and only then.
        g.ask(PlayerId(1), 1, true);
        assert!(g.waiting.is_none(), "not while a round is being settled");
        g.bout.as_mut().unwrap().phase = OVER;
        g.ask(PlayerId(1), 1, true);
        g.ask(PlayerId(2), 1, true);
        assert_eq!(g.pair, Some([PlayerId(1), PlayerId(2)]));
    }

    #[test]
    fn the_third_round_taken_ends_the_match() {
        let mut g = live();
        for round in 1..=TO_WIN {
            g.bout.as_mut().unwrap().phase = LIVE;
            g.bout.as_mut().unwrap().health = vec![HEALTH; 2];
            assert_eq!(
                g.wound(PlayerId(2), PlayerId(1), 100, 5, [0.; 2]),
                (100, true)
            );
            let b = g.bout.as_ref().unwrap();
            assert_eq!(b.score, [0, round]);
            assert_eq!(b.phase, if round == TO_WIN { OVER } else { ROUND });
        }
    }

    #[test]
    fn withdrawing_clears_a_wait_and_concedes_a_match() {
        let mut g = Ground::default();
        g.ask(PlayerId(1), 1, true);
        g.ask(PlayerId(1), 0, true);
        assert!(g.waiting.is_none() && g.quit.is_empty());
        let mut g = live();
        g.ask(PlayerId(2), 0, true);
        assert_eq!(g.quit, [PlayerId(2)]);
    }

    /// Every fighter in `ids` asks, the first with `wish`, the rest with a plain ask.
    fn formed(limit: u8, wish: u8, ids: impl IntoIterator<Item = u32>) -> Ground {
        let mut g = Ground::with_limit(limit);
        for (n, id) in ids.into_iter().enumerate() {
            g.ask(PlayerId(id), if n == 0 { wish } else { ASK }, true);
        }
        g
    }

    #[test]
    fn a_fighter_over_the_limit_is_refused_with_a_reason() {
        let mut g = formed(4, FORM_FREE, 1..=4);
        let f = g.forming.as_ref().unwrap();
        assert_eq!(
            (f.mode, &f.roster[..]),
            (
                FREE,
                &[PlayerId(1), PlayerId(2), PlayerId(3), PlayerId(4)][..]
            )
        );
        assert!(g.refused.is_empty());
        // The fifth, whatever they ask for, is told the match is full; the room says so to them alone.
        for wish in [ASK, FORM_TEAMS, FORM_FREE] {
            g.ask(PlayerId(5), wish, true);
        }
        assert_eq!(g.refused, [(PlayerId(5), FULL); 3]);
        assert_eq!(g.forming.as_ref().unwrap().roster.len(), 4);
        // One leaves: there is room again.
        g.ask(PlayerId(2), LEAVE, true);
        g.refused.clear();
        g.ask(PlayerId(5), ASK, true);
        assert!(g.refused.is_empty() && g.forming.as_ref().unwrap().roster.contains(&PlayerId(5)));
        // Once the match is under way an asker is told so, not let in.
        let roster = g.forming.take().unwrap().roster;
        g.bout = Some(fought(FREE, &roster));
        g.ask(PlayerId(6), ASK, true);
        g.ask(PlayerId(1), ASK, true);
        assert_eq!(
            g.refused,
            [(PlayerId(6), UNDER_WAY)],
            "a fighter asking again is not refused"
        );
        assert!(!g.fighting(PlayerId(6)) && g.forming.is_none());
        // A duel is never over any limit: two is the least a room may set.
        let mut g = Ground::with_limit(0);
        assert_eq!(g.limit(), 2);
        g.ask(PlayerId(1), ASK, true);
        g.ask(PlayerId(2), FORM_TEAMS, true);
        assert_eq!(
            g.pair,
            Some([PlayerId(1), PlayerId(2)]),
            "the first to ask chose a duel"
        );
    }

    #[test]
    fn teams_and_free_for_all_score() {
        // Teams fill alternately in joining order.
        let ids: Vec<_> = (1..=5).map(PlayerId).collect();
        let mut g = Ground {
            bout: Some(fought(TEAMS, &ids)),
            ..Ground::default()
        };
        let b = g.bout.as_ref().unwrap();
        assert_eq!(
            (&b.side[..], &b.mark[..], b.sides()),
            (&[0, 1, 0, 1, 0][..], &[0, 0, 1, 1, 2][..], 2)
        );
        // A team round ends only when the whole of one team is down.
        assert_eq!(
            g.wound(PlayerId(1), PlayerId(2), 100, 5, [0.; 2]),
            (100, true)
        );
        assert_eq!(
            g.bout.as_ref().unwrap().phase,
            LIVE,
            "one of team 1 still stands"
        );
        // The fallen wait out the round: they neither fire nor are struck.
        assert!(
            g.holding(PlayerId(2))
                && !g.opposed(PlayerId(1), PlayerId(2))
                && !g.opposed(PlayerId(2), PlayerId(1))
        );
        assert_eq!(
            g.wound(PlayerId(1), PlayerId(2), 10, 6, [0.; 2]),
            (0, false)
        );
        assert_eq!(
            g.wound(PlayerId(3), PlayerId(4), 100, 7, [0.; 2]),
            (100, true)
        );
        let b = g.bout.as_ref().unwrap();
        assert_eq!((&b.score[..], b.phase, b.took), (&[1, 0][..], ROUND, 0));
        assert_eq!(
            g.fell.iter().map(|f| f.0).collect::<Vec<_>>(),
            [PlayerId(2), PlayerId(4)]
        );
        // On the clock the team with more health left takes it, counted over all who stand.
        let b = g.bout.as_mut().unwrap();
        (b.phase, b.health) = (LIVE, vec![10, 60, 10, 60, 10]);
        b.call_time(100);
        assert_eq!((&b.score[..], b.took), (&[1, 1][..], 1), "120 against 30");
        (b.phase, b.health) = (LIVE, vec![40, 60, 40, 60, 40]);
        b.call_time(200);
        assert_eq!(
            (&b.score[..], b.took),
            (&[1, 1][..], 2),
            "level at 120: nobody"
        );

        // Free-for-all: every fighter is a side; the last standing takes the round.
        let ids: Vec<_> = (1..=4).map(PlayerId).collect();
        let mut g = Ground {
            bout: Some(fought(FREE, &ids)),
            ..Ground::default()
        };
        assert_eq!(g.bout.as_ref().unwrap().sides(), 4);
        assert!(ids
            .iter()
            .all(|&a| ids.iter().all(|&b| g.opposed(a, b) == (a != b))));
        for target in [2, 3] {
            assert_eq!(
                g.wound(PlayerId(1), PlayerId(target), 100, 5, [0.; 2]),
                (100, true)
            );
            assert_eq!(g.bout.as_ref().unwrap().phase, LIVE);
        }
        assert_eq!(
            g.wound(PlayerId(4), PlayerId(1), 100, 9, [0.; 2]),
            (100, true)
        );
        let b = g.bout.as_ref().unwrap();
        assert_eq!(
            (&b.score[..], b.phase, b.took),
            (&[0, 0, 0, 1][..], ROUND, 3)
        );
        // On the clock the healthiest takes it; two level at the top, nobody does.
        let b = g.bout.as_mut().unwrap();
        (b.phase, b.health) = (LIVE, vec![30, 0, 80, 70]);
        b.call_time(100);
        assert_eq!((&b.score[..], b.took), (&[0, 0, 1, 1][..], 2));
        (b.phase, b.health) = (LIVE, vec![80, 0, 80, 70]);
        b.call_time(200);
        assert_eq!(
            (&b.score[..], b.took),
            (&[0, 0, 1, 1][..], 4),
            "level at the top: nobody"
        );
        // Three rounds take the match.
        for _ in 0..2 {
            let b = g.bout.as_mut().unwrap();
            (b.phase, b.health) = (LIVE, vec![100; 4]);
            for target in [1, 2, 4] {
                g.wound(PlayerId(3), PlayerId(target), 100, 300, [0.; 2]);
            }
        }
        let b = g.bout.as_ref().unwrap();
        assert_eq!(
            (&b.score[..], b.phase, b.took),
            (&[0, 0, 3, 1][..], OVER, 2)
        );
    }

    #[test]
    fn teammates_cannot_wound_each_other() {
        let ids: Vec<_> = (1..=4).map(PlayerId).collect();
        let mut g = Ground {
            bout: Some(fought(TEAMS, &ids)),
            ..Ground::default()
        };
        // 1 and 3 are one team, 2 and 4 the other.
        for (a, b) in [(1, 3), (3, 1), (2, 4), (4, 2)] {
            assert!(
                !g.opposed(PlayerId(a), PlayerId(b)),
                "{a} and {b} are teammates"
            );
            assert_eq!(
                g.wound(PlayerId(a), PlayerId(b), 100, 5, [0.; 2]),
                (0, false)
            );
        }
        assert!(g.opposed(PlayerId(1), PlayerId(2)) && g.opposed(PlayerId(4), PlayerId(3)));
        assert_eq!(g.bout.as_ref().unwrap().health, [100; 4]);
        assert!(g.fell.is_empty());
    }

    #[test]
    fn no_request_can_raise_the_limit() {
        assert_eq!(MOST, 16);
        let mut g = formed(3, FORM_TEAMS, [1]);
        for player in 2..=40u32 {
            for wish in LEAVE..=FORM_FREE {
                g.ask(PlayerId(player), wish, true);
                if wish == LEAVE {
                    g.ask(PlayerId(player), ASK, true);
                }
                assert_eq!(g.limit(), 3);
                assert!(g.forming.as_ref().is_none_or(|f| f.roster.len() <= 3));
            }
        }
        assert!(g.refused.iter().all(|&(p, why)| why == FULL && p.0 > 1));
        assert_eq!(g.forming.as_ref().unwrap().roster.len(), 3);
    }
}
