//! How a mob gets past what stands in its way.
use super::{
    footsteps::{apart, Footsteps, Place},
    *,
};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_6};

/// How far its way has to be free before it goes straight on again (m).
const SEES: f32 = 0.8;
/// So near it is at a place (m).
const THERE: f32 = 0.05;
/// So near, it may go on to the next one (m).
const NEAR: f32 = 0.5;
/// If who it is after went this far (m), its way around something may be another.
const ELSEWHERE: f32 = 2.;
/// For so many ticks it tries to get on, and after so many more it tries again.
const PATIENCE: u64 = 30;
const AGAIN: u64 = 180;
/// It is held if it gets less far than a quarter of its steps in so many ticks. Then one
/// that cannot slip past the others rests for so many.
const CHECKS: u64 = 16;
const RESTS: u64 = 60;
/// Every so many ticks it looks for a better way.
const LOOKS: u64 = 8;
/// And where something stops it on a known way, how soon it gives that up.
const SOON: u64 = 2;
/// How many places of its own way it remembers, and how far apart they are (m).
const MOST: usize = 128;
const APART: f32 = 0.3;
/// The radius of a small one on the way that somebody went (m). At walls that makes it
/// narrower than they are, as it cuts the corners between their footsteps.
const SLIM: f32 = 0.37;

/// What a mob knows of its way.
#[derive(Default)]
pub(super) struct Way {
    /// Unless it goes straight on.
    round: Option<Round>,
    /// The footstep that it goes to, by its number.
    lead: Option<u32>,
    /// Where it has been since it runs after somebody.
    back: Vec<Place>,
    /// The latest footstep so far that it went to, or how many of its own are left.
    mark: Option<(MobState, u32)>,
    /// So long it may take to get there. Then it lets that way go, and for a while it
    /// only takes what comes after that.
    until: u64,
    lost: bool,
    /// Where it was at the last check, and whether the others have held it there since
    /// the one before.
    seen: Place,
    held: bool,
    rests: u64,
}

/// A mob on its way around something: along that, until it is nearer to where it wants
/// than it was before.
#[derive(Clone, Copy)]
struct Round {
    /// It passes on the left (1) or on the right.
    side: f32,
    heading: f32,
    /// How far it was from its goal (m), and where that was.
    left: f32,
    goal: Place,
}

/// Where it wants to be, and who shows it the way.
pub(super) struct Goal<'a> {
    pub place: Place,
    pub steps: Option<&'a Footsteps>,
    /// How far it walks in this tick (m).
    pub stride: f32,
    pub tick: u64,
}

impl Mob {
    /// Where a step takes it, on the way of somebody else or its own that it `knows`, or
    /// anywhere else.
    fn step(
        &self,
        room: &RoomMovement,
        knows: bool,
        from: [f32; 2],
        feet: f32,
        to: [f32; 2],
    ) -> [f32; 2] {
        let radius = if knows && self.tier == 1 {
            SLIM
        } else {
            tier_stats(self.tier).3
        };
        room.tread_at(from, to, radius, feet, mob_height(self.tier))
    }

    /// Whether it gets straight from where it is to another place, with steps this long:
    /// shorter ones run into corners that longer ones pass.
    fn gets(&self, room: &RoomMovement, knows: bool, to: Place, stride: f32) -> bool {
        let (from, mut z) = ([self.x, self.y], self.support.z);
        // Cheaper than all the steps up to a wall.
        let over = |[x, y, z]: Place| [x, y, z + rooms::MOB_STEP + 0.1];
        if walled(room.ground(), over([from[0], from[1], z]), over(to)) {
            return false;
        }
        let way = [to[0] - from[0], to[1] - from[1]];
        let count = way[0].hypot(way[1]) / stride.max(0.05);
        let mut last = from;
        for i in 1..=count.ceil() as u32 {
            let k = (i as f32 / count).min(1.);
            let next = [0, 1].map(|n| from[n] + k * way[n]);
            if self.step(room, knows, last, z, next) != next {
                return false;
            }
            z = mob_floor(room.ground(), next, z);
            last = next;
        }
        (z - to[2]).abs() < rooms::MOB_STEP
    }

    /// The next place on its way: back where it came from, or after somebody else.
    fn next(&mut self, room: &RoomMovement, goal: &Goal<'_>) -> Option<Place> {
        let home = self.state == MobState::Return;
        loop {
            let (place, then) = if home {
                let mut back = self.way.back.iter().rev().copied();
                (back.next()?, back.next())
            } else {
                let (steps, n) = (goal.steps?, self.way.lead?);
                (steps.at(n)?, steps.at(n + 1))
            };
            // Others may keep it from getting quite there.
            let far = dist((self.x, self.y), (place[0], place[1]));
            let past =
                far < NEAR && then.is_some_and(|then| self.gets(room, true, then, goal.stride));
            if far > THERE && !past {
                return Some(place);
            }
            if home {
                self.way.back.pop();
            } else {
                self.way.lead = self.way.lead.map(|n| n + 1);
            }
        }
    }

    /// Finds the latest place on that way that it gets to.
    fn look(&mut self, room: &RoomMovement, goal: &Goal<'_>) {
        let gets = |p| self.gets(room, true, p, goal.stride);
        if self.state == MobState::Return {
            let latest = self.way.back.iter().rposition(|&p| gets(p));
            self.way.back.truncate(latest.map_or(0, |i| i + 1));
        } else {
            let after = self.way.mark.filter(|_| self.way.lost).map(|(_, n)| n);
            self.way.lead = goal.steps.and_then(|s| s.latest(after, gets));
        }
    }

    /// It goes straight to where it wants.
    fn let_go(&mut self) {
        self.way.lead = None;
        if self.state == MobState::Return {
            self.way.back.clear();
        }
    }

    /// Whether it still gets on, and need not let that way go.
    fn gets_on(&mut self, place: Place, goal: &Goal<'_>) -> bool {
        let way = &mut self.way;
        let home = self.state == MobState::Return;
        let here = way.lead.filter(|_| !home).unwrap_or(way.back.len() as u32);
        let before = way.mark.filter(|(state, _)| *state == self.state);
        if before.is_none_or(|(_, n)| if home { here < n } else { here > n }) {
            let far = dist((self.x, self.y), (place[0], place[1]));
            way.mark = Some((self.state, here));
            way.until = goal.tick + PATIENCE + (1.5 * far / goal.stride.max(0.01)) as u64;
            way.lost = false;
        } else if goal.tick >= way.until {
            way.lost = true;
            way.until = goal.tick + AGAIN;
            self.let_go();
            return false;
        }
        true
    }

    /// One step on that way, unless there is none or something is in it.
    fn follows(&mut self, room: &RoomMovement, goal: &Goal<'_>) -> bool {
        let Some(place) = self.next(room, goal) else {
            return false;
        };
        if !self.gets_on(place, goal) {
            return false;
        }
        let from = [self.x, self.y];
        let way = [place[0] - from[0], place[1] - from[1]];
        let far = way[0].hypot(way[1]);
        let k = (goal.stride / far).min(1.);
        let to = [from[0] + k * way[0], from[1] + k * way[1]];
        let next = self.step(room, true, from, self.support.z, to);
        let free = dist(next.into(), from.into()) >= 0.5 * k * far;
        if free {
            self.face = way[1].atan2(way[0]);
            self.way.round = None;
            [self.x, self.y] = next;
        } else {
            self.way.until = self.way.until.min(goal.tick + SOON);
        }
        free
    }

    /// Whether it is kept apart from another one. Not from one on another floor. And a
    /// small one that is held gets past a bigger one, between its legs.
    pub(super) fn minds(&self, other: &Mob) -> bool {
        let rise = other.support.z - self.support.z;
        let slips = |a: &Mob, b: &Mob| a.way.held && a.tier == 1 && b.tier > 1;
        rise < mob_height(self.tier)
            && -rise < mob_height(other.tier)
            && !slips(self, other)
            && !slips(other, self)
    }

    /// Whether it waits for the others to make way.
    fn waits(&mut self, goal: &Goal<'_>) -> bool {
        if goal.tick < self.way.rests {
            return true;
        }
        let here = [self.x, self.y, self.support.z];
        if (goal.tick + self.id.get() as u64).is_multiple_of(CHECKS) {
            let enough = 0.25 * CHECKS as f32 * goal.stride;
            self.way.held = apart(self.way.seen, here) < enough;
            self.way.seen = here;
            if self.way.held && self.tier > 1 {
                self.way.rests = goal.tick + RESTS;
                // It has to get a chance before the next check.
                self.way.seen = [f32::MAX; 3];
            }
        }
        false
    }

    /// Whoever runs after somebody remembers the way, without its detours.
    fn remember(&mut self) {
        let here = [self.x, self.y, self.support.z];
        let way = &mut self.way;
        if self.state == MobState::Chase {
            if let Some(i) = way.back.iter().position(|&p| apart(p, here) < APART) {
                way.back.truncate(i + 1);
            } else {
                way.back.push(here);
            }
            if way.back.len() > MOST {
                way.back.remove(0);
            }
            return;
        }
        way.lead = None;
        if self.state != MobState::Return {
            (way.mark, way.lost) = (None, false);
            (way.seen, way.held, way.rests) = ([f32::MAX; 3], false, 0);
        }
        if self.state == MobState::Idle {
            way.back.clear();
        }
    }

    /// Its step from where it stood to where it is now, as far as the room lets it.
    /// What it does not slip along it gets past on the footsteps of whom it is after, or
    /// on those of its own that brought it here. Without any it walks around: to one side,
    /// until its way is free. Some go left and some right.
    pub(super) fn tread(&mut self, room: &RoomMovement, from: [f32; 2], goal: Option<Goal<'_>>) {
        let way = [self.x - from[0], self.y - from[1]];
        [self.x, self.y] = from;
        self.remember();
        let Some(goal) = goal else {
            self.way.round = None;
            let to = [from[0] + way[0], from[1] + way[1]];
            [self.x, self.y] = self.step(room, false, from, self.support.z, to);
            return;
        };
        if self.waits(&goal) {
            return;
        }
        let looks = (goal.tick + self.id.get() as u64).is_multiple_of(LOOKS);
        if looks && self.way.lead.is_none() && self.state == MobState::Chase {
            // In a building the way to somebody is hardly ever straight.
            let [x, y, z] = goal.place;
            let inside = z - floor_from(room.ground(), [x, y], z) > rooms::MOB_STEP;
            if (self.way.held || inside) && !self.gets(room, false, goal.place, goal.stride) {
                self.look(room, &goal);
            }
        }
        if self.way.lost && goal.tick >= self.way.until {
            (self.way.mark, self.way.lost) = (None, false);
        }
        if self.next(room, &goal).is_some() {
            if looks && self.gets(room, false, goal.place, goal.stride) {
                self.let_go();
            } else {
                if self.follows(room, &goal) {
                    return;
                }
                self.look(room, &goal);
                if self.follows(room, &goal) {
                    return;
                }
                self.let_go();
            }
        }
        let far = way[0].hypot(way[1]);
        let left = dist(from.into(), (goal.place[0], goal.place[1]));
        let ahead = way[1].atan2(way[0]);
        let to = |heading: f32, far: f32| {
            let (sin, cos) = heading.sin_cos();
            [from[0] + far * cos, from[1] + far * sin]
        };
        let feet = self.support.z;
        let tread = |mob: &Self, p| mob.step(room, false, from, feet, p);
        let free = |mob: &Self, p| tread(mob, p) == p;
        // Right above or below it there is no way to go on.
        let straight = if left < SEES && (feet - goal.place[2]).abs() >= rooms::MOB_STEP {
            None
        } else if let Some(round) = self.way.round {
            let better = left < round.left - THERE || apart(goal.place, round.goal) > ELSEWHERE;
            (better && free(self, to(ahead, SEES.min(left).max(far)))).then(|| to(ahead, far))
        } else {
            let next = tread(self, to(ahead, far));
            (dist(next.into(), from.into()) >= 0.5 * far).then_some(next)
        };
        if let Some(next) = straight {
            self.way.round = None;
            [self.x, self.y] = next;
            return;
        }
        if self.way.round.is_none() || looks {
            self.look(room, &goal);
        }
        let even = self.id.get().is_multiple_of(2);
        let side = if even { 1. } else { -1. };
        // First where the thing is that it goes around, then away from that.
        let (mut round, turn) = match self.way.round {
            Some(round) => (round, -FRAC_PI_2),
            None => {
                let round = Round {
                    side,
                    heading: ahead,
                    left,
                    goal: goal.place,
                };
                (round, FRAC_PI_6)
            }
        };
        let turns = (0..12).map(|i| turn + f32::from(i as u8) * FRAC_PI_6);
        let headings = turns.map(|turn| round.heading + round.side * turn);
        match headings.into_iter().find(|&h| free(self, to(h, far))) {
            Some(heading) => {
                round.heading = heading;
                self.face = heading.sin().atan2(heading.cos());
                [self.x, self.y] = to(heading, far);
            }
            // The other way, then.
            None => round.side = -round.side,
        }
        self.way.round = Some(round);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{ClientId, HostConfig, ManualClock, Role, TicketClaims, ZoneHost};
    use distributed_game_world::masonry::{Building, House};
    use std::sync::Arc;

    fn host(zone: &str, clock: &ManualClock) -> ZoneHost<MobPit> {
        let config = RoomConfig::for_zone(zone, game_sim::mobpit::DEFAULT_SEED).unwrap();
        ZoneHost::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
    }

    fn join(room: &mut ZoneHost<MobPit>, zone: &str) -> ClientId {
        let claims = TicketClaims::new("bait", zone, u64::MAX, "hunt", Role::Player);
        room.join(&claims, 0, "").unwrap().client
    }

    /// A mob after somebody, with nobody else in the room.
    struct Hunt {
        room: ZoneHost<MobPit>,
        clock: ManualClock,
        client: ClientId,
        player: PlayerId,
        mob: usize,
    }

    impl Hunt {
        fn new(zone: &str, id: u32, tier: u8, from: [f32; 2], player: [f32; 2]) -> Self {
            let clock = ManualClock::new();
            let mut room = host(zone, &clock);
            let client = join(&mut room, zone);
            let pit = room.zone_mut();
            for mob in &mut pit.mobs {
                (mob.state, mob.respawn_at) = (MobState::Dead, u64::MAX);
            }
            pit.place_mob(id, from[0], from[1]);
            let z = floor_at(pit.movement.ground(), player[0], player[1]);
            let (&who, p) = pit.players.iter_mut().next().unwrap();
            [p.state.x, p.state.y, p.state.z] = [player[0], player[1], z];
            let i = id as usize - 1;
            let mob = &mut pit.mobs[i];
            (mob.tier, mob.home) = (tier, (player[0], player[1]));
            (mob.state, mob.target) = (MobState::Chase, Some(who));
            Self {
                room,
                clock,
                client,
                player: who,
                mob: i,
            }
        }

        fn mob(&self) -> &Mob {
            &self.room.zone().mobs[self.mob]
        }

        fn at(&self) -> Place {
            let mob = self.mob();
            [mob.x, mob.y, mob.support.z]
        }

        fn tick(&mut self) {
            let pit = self.room.zone_mut();
            (
                pit.players.get_mut(&self.player).unwrap().hp,
                pit.mobs[self.mob].hp,
            ) = (100, 9999);
            self.clock.advance(Duration::from_micros(33_334));
            self.room.advance();
            self.room.drain_outbound();
        }

        /// How often it turns back in so many ticks.
        fn turns(&mut self, ticks: usize) -> usize {
            let path: Vec<Place> = (0..ticks)
                .map(|_| {
                    self.tick();
                    self.at()
                })
                .collect();
            let back = |p: &&[Place]| {
                let [a, b] = [0, 1].map(|i| [0, 1].map(|k| p[i + 1][k] - p[i][k]));
                a[0] * b[0] + a[1] * b[1] < 0.
            };
            path.windows(3).filter(back).count()
        }

        /// Somebody walks along these places, cutting corners, and then stands still. After
        /// how many ticks does it get at them there?
        fn walk(&mut self, way: &[[f32; 2]]) -> Option<usize> {
            let mut way = way.iter().peekable();
            let ticks = (0..30 * 40).find(|&tick| {
                let p = self.room.zone().players[&self.player].state;
                let near = |to: &&[f32; 2]| dist((p.x, p.y), (**to).into()) < 0.5;
                while way.next_if(near).is_some() {}
                let input = way.peek().map_or_else(PitInput::default, |to| {
                    let (sin, cos) = (to[1] - p.y).atan2(to[0] - p.x).sin_cos();
                    PitInput {
                        mx: (127. * cos) as i8,
                        my: (127. * sin) as i8,
                        ..PitInput::default()
                    }
                });
                let (n, input) = (tick as u32 + 1, input.to_payload());
                self.room.push_input(self.client, n, n, &input);
                let before = self.mob().state;
                self.tick();
                let strikes = self.mob().state == MobState::Windup && before != MobState::Windup;
                way.peek().is_none() && strikes
            });
            let p = self.room.zone().players[&self.player].state;
            assert!(way.peek().is_none(), "a wall at {:?}", [p.x, p.y, p.z]);
            ticks
        }
    }

    #[test]
    fn a_mob_walks_around_a_building() {
        // Straight across a market stall, and across a house with its yard.
        for (zone, from, to) in [
            ("pit.1.3", [-10.5, -2.], [-7.5, -2.]),
            ("pit.1.2", [10., -17.], [10., -1.5]),
        ] {
            for id in [1, 2] {
                let mut hunt = Hunt::new(zone, id, 1, from, to);
                let ticks = hunt.walk(&[to]);
                println!("{zone}, mob {id}: {ticks:?} ticks");
                let at = hunt.at();
                assert!(ticks.is_some(), "mob {id} is stuck in {zone} at {at:?}");
            }
        }
    }

    /// Places in the house of a room, each along its front and into it from there (mm).
    fn way(zone: &str, of: impl Fn(&House) -> Vec<[i16; 2]>) -> Vec<[f32; 2]> {
        let config = RoomConfig::for_zone(zone, game_sim::mobpit::DEFAULT_SEED).unwrap();
        let site = rooms::ruin::building(config.seed, config.room).unwrap();
        let Building::House(house) = site.what else {
            panic!("no house in {zone}");
        };
        let [wide, deep] = house.size();
        let place = |[a, d]: [i16; 2]| {
            let [a, d] = [a, d].map(|v| 1e-3 * f32::from(v));
            let x = (a + 0.05 - 0.5 * wide) * if house.mirrored { -1. } else { 1. };
            let y = d + 3.58 - 0.5 * deep;
            let [x, y] = [[x, y], [-y, x], [-x, -y], [y, -x]][usize::from(site.turn % 4)];
            [site.at[0] + x, site.at[1] + y]
        };
        of(&house).into_iter().map(place).collect()
    }

    /// From the street through the door and into the bedroom.
    fn bedroom() -> (&'static str, Vec<[f32; 2]>) {
        let way = way("pit.1.2", |h| {
            let door = h.door().along.iter().sum::<i16>() / 2;
            vec![[door, -4200], [door, 2820], [1000, 2820]]
        });
        ("pit.1.2", way)
    }

    /// From the street through a gate and the door and up the stairs.
    fn upstairs() -> (&'static str, Vec<[f32; 2]>) {
        let way = way("pit.0.4", |h| {
            let (door, end) = (h.door().along.iter().sum::<i16>() / 2, h.landing());
            vec![[door, -4200], [door, 2000], [650, 1300], [650, end + 400]]
        });
        ("pit.0.4", way)
    }

    /// It is this much further back on the street.
    fn behind(way: &[[f32; 2]], far: f32) -> [f32; 2] {
        let [a, b] = [way[0], way[1]];
        let k = far / dist(a.into(), b.into());
        [0, 1].map(|i| a[i] - k * (b[i] - a[i]))
    }

    #[test]
    fn a_scarab_comes_into_a_house_and_finds_its_way_back() {
        for (zone, way) in [bedroom(), upstairs()] {
            for id in [1, 2] {
                let mut hunt = Hunt::new(zone, id, 1, behind(&way, 4.), way[0]);
                let ticks = hunt.walk(&way);
                let at = hunt.at();
                println!("{zone}, mob {id}: {ticks:?} ticks, at {at:?}");
                assert!(ticks.is_some(), "mob {id} is stuck in {zone} at {at:?}");
                let player = hunt.player;
                let back = (0..30 * 40).find(|_| {
                    let pit = hunt.room.zone_mut();
                    pit.players.get_mut(&player).unwrap().dead_until = Some(u64::MAX);
                    hunt.tick();
                    hunt.mob().state == MobState::Idle
                });
                let at = hunt.at();
                println!("{zone}, mob {id}: {back:?} ticks back, at {at:?}");
                assert!(back.is_some(), "mob {id} stays in {zone} at {at:?}");
            }
        }
    }

    #[test]
    fn a_mob_leaves_a_yard_by_its_gate() {
        // Around the yard, through the gate and along the fence.
        let way = [[-6., 13.], [-6., 9.6], [-3.5, 9.6], [-3.5, 13.5]];
        for id in [1, 2] {
            let mut hunt = Hunt::new("pit.0.4", id, 1, [-6.5, 6.], way[0]);
            let ticks = hunt.walk(&way);
            println!("out of the yard, mob {id}: {ticks:?} ticks");
            assert!(ticks.is_some(), "mob {id} is stuck at {:?}", hunt.at());
        }
    }

    #[test]
    fn a_scarab_gets_through_a_gate_with_bigger_ones_at_its_back() {
        let way = [[0., 6.], [-2., 9.6], [-10.5, 9.6], [-10., 6.5]];
        let mut hunt = Hunt::new("pit.0.4", 1, 1, [-1.5, 3.2], way[0]);
        let pit = hunt.room.zone_mut();
        for (id, [x, y]) in [(2, [-1.9, 4.6]), (3, [2.5, 7.])] {
            pit.place_mob(id, x, y);
            let mob = &mut pit.mobs[id as usize - 1];
            (mob.tier, mob.hp, mob.home) = (2, 9999, (x, y));
            (mob.state, mob.target) = (MobState::Chase, Some(hunt.player));
        }
        let ticks = hunt.walk(&way);
        println!("through the gate: {ticks:?} ticks");
        assert!(ticks.is_some(), "it is stuck at {:?}", hunt.at());
        // Those wait in front of the house, and do not jostle all the time.
        for mob in [1, 2] {
            hunt.mob = mob;
            let turns = hunt.turns(300);
            println!("turns of {mob}: {turns}");
            assert!(turns < 30, "{mob} trembles: {turns}");
        }
    }

    #[test]
    fn a_scarab_in_the_living_room_takes_the_stairs_at_once() {
        for from in [[-10., 8.], [-11.5, 8.5], [-13., 8.], [-13.5, 6.8]] {
            for id in [1, 2] {
                let way = [[-10.2, 9.59], [-10., 6.4], [-9.9, 5.57], [-14., 5.57]];
                let mut hunt = Hunt::new("pit.0.4", id, 1, from, way[0]);
                let pit = hunt.room.zone_mut();
                pit.mobs[hunt.mob].support.z = 0.609;
                pit.mobs[hunt.mob].contact = None;
                let p = pit.players.get_mut(&hunt.player).unwrap();
                p.state.z = 0.609;
                let ticks = hunt.walk(&way);
                println!("up from {from:?}, mob {id}: {ticks:?} ticks");
                // That is 9 m at most, and maybe a hit on the way.
                assert!(ticks.is_some_and(|t| t < 170), "{:?}", hunt.at());
            }
        }
    }

    #[test]
    fn a_sleeping_room_remembers_who_was_upstairs() {
        let (zone, way) = upstairs();
        let mut hunt = Hunt::new(zone, 1, 1, behind(&way, 4.), way[0]);
        assert!(hunt.walk(&way).is_some());
        let high = hunt.room.zone().players[&hunt.player].state.z;
        assert!(high > 2.);
        let bytes = hunt.room.hibernate_state().unwrap();
        let mut room = host(zone, &ManualClock::new());
        let home = room.zone().mobs[0].home;
        room.restore(&bytes, "");
        // The mob has no way back any more.
        let mob = &room.zone().mobs[0];
        assert_eq!((mob.x, mob.y), home);
        assert!(mob.support.z < 0.3);
        join(&mut room, zone);
        let state = room.zone().players.values().next().unwrap().state;
        assert!((state.z - high).abs() < 0.02, "{state:?} instead of {high}");
    }

    #[test]
    fn mobs_on_two_floors_do_not_push_each_other() {
        let mut hunt = Hunt::new("pit.0.4", 1, 1, [0., 6.], [0., 6.]);
        let pit = hunt.room.zone_mut();
        pit.place_mob(2, 0.2, 6.);
        assert!(pit.mobs[0].minds(&pit.mobs[1]) && pit.mobs[1].minds(&pit.mobs[0]));
        pit.mobs[0].support.z = 2.7;
        assert!(!pit.mobs[0].minds(&pit.mobs[1]) && !pit.mobs[1].minds(&pit.mobs[0]));
    }

    #[test]
    fn what_is_too_big_for_a_door_stays_outside() {
        let (zone, way) = bedroom();
        for tier in [2, 3, 4] {
            let mut hunt = Hunt::new(zone, 1, tier, behind(&way, 4.), way[0]);
            assert_eq!(hunt.walk(&way), None, "a {tier} is in the house");
            let turns = hunt.turns(90);
            println!("{tier} turns {turns} times at {:?}", hunt.at());
            assert!(turns < 3, "a {tier} trembles");
            assert!(hunt.at()[2] < 0.3);
        }
    }

    #[test]
    fn a_wall_is_between_a_mob_and_whoever_is_behind_it() {
        // In the bedroom by the wall, and on the grass.
        for (inside, x) in [(true, 5.2), (false, 2.8)] {
            let mut hunt = Hunt::new("pit.1.2", 1, 1, [4., -10.], [x, -10.]);
            let p = hunt.room.zone_mut().players.get_mut(&hunt.player);
            p.unwrap().state.z = if inside { 0.609 } else { 0. };
            hunt.tick();
            assert_eq!(hunt.mob().state == MobState::Windup, !inside);
            // Nor does one at rest see them.
            let pit = hunt.room.zone_mut();
            (pit.mobs[0].state, pit.mobs[0].target) = (MobState::Idle, None);
            hunt.tick();
            assert_eq!(hunt.mob().state == MobState::Chase, !inside);
        }
    }

    #[test]
    fn a_scarab_falls_with_the_stairs() {
        let (zone, way) = upstairs();
        let mut hunt = Hunt::new(zone, 1, 1, behind(&way, 4.), way[0]);
        assert!(hunt.walk(&way).is_some());
        let at = hunt.at();
        assert!(at[2] > 1.5);
        let ruin = hunt.room.zone_mut().ruin.as_mut().unwrap();
        ruin.blast(Killer::Nobody, at, 40.);
        let feet: Vec<f32> = (0..30)
            .map(|_| {
                hunt.tick();
                hunt.at()[2]
            })
            .collect();
        assert!(feet[29] < at[2] - 1.);
    }
}
