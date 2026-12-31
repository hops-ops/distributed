//! Walls of stones between two rooms. Each room has the half on its own ground: it
//! alone says what breaks there, and tells the other one, where the same stones stand
//! in the way.
use super::*;
use crate::seams::WallNews;
use game_sim::arena::HALF;

/// How many ticks news of a wall wait for more of the same.
const NEWS: u64 = 8;
/// The hardest blow that comes from another room, next to a plain one.
const HARDEST: f32 = 16.;

/// A blow, or a charge, that reaches the stones of the next room. The place is in the
/// coordinates of that room.
#[derive(Clone, Debug, PartialEq, GameRecord)]
pub struct BlowNextDoor {
    /// The room that whoever did it is in, their name, and that of their animal.
    pub source: String,
    pub by: String,
    pub companion: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Which way it goes. A charge goes every way: nothing.
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
    /// Next to a plain blow, or to the smallest charge.
    pub force: f32,
}

impl MobPit {
    /// Whether a place is past the middle of a wall of stones, so that what stands
    /// there is the next room's: which way that is.
    fn beyond(&self, [x, y, _]: [f32; 3]) -> Option<(i32, i32)> {
        let mut sides = rooms::DOORWAYS.iter();
        let past = |(bit, (dx, dy)): &&(u8, (i32, i32))| {
            self.movement.fenced() & bit != 0 && *dx as f32 * x + *dy as f32 * y > HALF - 0.01
        };
        sides.find(past).map(|&(_, step)| step)
    }

    /// Somebody strikes the stones at a place, or runs into them.
    pub(super) fn strike_stones(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        player: PlayerId,
        at: [f32; 3],
        way: [f32; 3],
        force: f32,
    ) {
        if let Some(step) = self.beyond(at) {
            self.blow_next_door(ctx, player, step, at, way, force);
        } else if let Some(ruin) = &mut self.ruin {
            ruin.blow(Killer::Here(player), at, way, force);
        }
    }

    /// A charge that goes off here shakes the walls of the next rooms as well.
    pub(super) fn blast_next_door(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        player: PlayerId,
        at: [f32; 3],
        power: f32,
    ) {
        for (bit, step) in rooms::DOORWAYS {
            let far = HALF - step.0 as f32 * at[0] - step.1 as f32 * at[1];
            if self.movement.fenced() & bit != 0 && far < ruin::reach(power) {
                self.blow_next_door(ctx, player, step, at, [0.; 3], power);
            }
        }
    }

    fn blow_next_door(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        player: PlayerId,
        step: (i32, i32),
        [x, y, z]: [f32; 3],
        [dx, dy, dz]: [f32; 3],
        force: f32,
    ) {
        let Some(p) = self.players.get(&player) else {
            return;
        };
        let (rx, ry) = self.room.room;
        let blow = BlowNextDoor {
            source: ctx.zone_id().to_owned(),
            by: p.name.clone(),
            companion: p.companion_credit(),
            x: x - step.0 as f32 * rooms::ROOM_SIZE,
            y: y - step.1 as f32 * rooms::ROOM_SIZE,
            z,
            dx,
            dy,
            dz,
            force,
        };
        let to = room_zone((rx + step.0, ry + step.1));
        ctx.send_zone_for(player, &to, &PitMessage::Blow(blow));
    }

    /// A blow from the room `step` away.
    pub(super) fn receive_blow(&mut self, from: &ZoneSender, step: (i32, i32), blow: BlowNextDoor) {
        let (Some(principal), Some(ruin)) = (from.principal.clone(), &mut self.ruin) else {
            return;
        };
        let at = [blow.x, blow.y, blow.z];
        let way = [blow.dx, blow.dy, blow.dz];
        let numbers = at.iter().chain(&way).chain([&blow.force]);
        // It comes from there, or from the line between both rooms.
        let out = step.0 as f32 * blow.x + step.1 as f32 * blow.y;
        if !numbers.copied().all(f32::is_finite) || out < HALF - 0.6 || blow.force <= 0. {
            return;
        }
        let by = Killer::Next {
            principal,
            source: blow.source,
            name: blow.by,
            companion: blow.companion,
        };
        if way == [0.; 3] {
            ruin.blast(by, at, blow.force.min(blast::BOMB));
        } else {
            ruin.blow(by, at, way, blow.force.min(HARDEST));
        }
    }

    /// Tell the next rooms what is left of the walls here, if that has changed.
    pub(super) fn tell_walls(&mut self, ctx: &mut Ctx<'_, Self>) {
        if !self.walls_changed || !ctx.tick().is_multiple_of(NEWS) {
            return;
        }
        self.walls_changed = false;
        let (x, y) = self.room.room;
        for (side, (_, step)) in rooms::DOORWAYS.into_iter().enumerate() {
            let Some(ruin) = &self.ruin else {
                return;
            };
            let (gone, damage) = ruin.wall(0, side);
            if std::mem::replace(&mut self.walls_told[side], gone) != gone {
                let to = room_zone((x + step.0, y + step.1));
                let seed = self.room.seed;
                let news = WallNews {
                    x,
                    y,
                    seed,
                    gone,
                    damage,
                };
                self.landscape.send_seam(ctx, to, PitMessage::Wall(news));
            }
        }
    }

    pub(super) fn hear_walls(&mut self, news: &[WallNews]) {
        for wall in news.iter().filter(|wall| wall.seed == self.room.seed) {
            if let (Some(side), Some(ruin)) = (wall.side(self.room.room), &mut self.ruin) {
                ruin.hear(side, &wall.damage);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{ClientId, HostConfig, ManualClock, Role, TicketClaims, ZoneHost};
    use std::sync::Arc;

    /// Two rooms with a wall of stones between them, the second one east of the first.
    struct Pair {
        clock: ManualClock,
        rooms: [ZoneHost<MobPit>; 2],
        player: (PlayerId, ClientId),
        seq: u32,
    }

    impl Pair {
        fn host(clock: &ManualClock, zone: &str) -> ZoneHost<MobPit> {
            let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
            ZoneHost::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
        }

        fn new(west: (i32, i32)) -> Self {
            let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
            let mut rooms = [west, (west.0 + 1, west.1)].map(|at| {
                let mut room = Self::host(&clock, &room_zone(at));
                room.zone_mut().mobs.clear();
                room
            });
            let claims = TicketClaims::new("mason", room_zone(west), u64::MAX, "p", Role::Player);
            let client = rooms[0].join(&claims, 0, "").unwrap().client;
            let player = *rooms[0].zone().players.keys().next().unwrap();
            Self {
                clock,
                rooms,
                player: (player, client),
                seq: 0,
            }
        }

        /// One tick of both rooms, and what they tell each other. How many messages
        /// about walls that were.
        fn tick(&mut self, input: PitInput) -> usize {
            self.seq += 1;
            self.rooms[0].push_input(self.player.1, self.seq, self.seq, &input.to_payload());
            self.clock.advance(Duration::from_micros(33_334));
            let mut news = 0;
            for from in 0..2 {
                self.rooms[from].advance();
                self.rooms[from].drain_outbound();
                for envelope in self.rooms[from].take_zone_messages() {
                    let to = &mut self.rooms[1 - from];
                    if envelope.to == to.zone_id() {
                        let message = PitMessage::decode_event(envelope.type_id, &envelope.payload);
                        let wall = matches!(message, Ok(Some(PitMessage::Wall(_))));
                        news += usize::from(wall);
                        to.deliver_zone(envelope).unwrap();
                    }
                }
            }
            news
        }

        /// The damage to the half that a room has, as that room and as the other one
        /// know it.
        fn half(&self, of: usize) -> [(u32, Vec<u8>); 2] {
            [(of, 0), (1 - of, 1)].map(|(room, half)| {
                let ruin = self.rooms[room].zone().ruin.as_ref().unwrap();
                ruin.wall(half, room)
            })
        }
    }

    /// The first room with a wall of stones on its east side and nothing else near.
    fn field() -> (i32, i32) {
        (0..40)
            .map(|i| (i % 8, i / 8))
            .find(|&(x, y)| {
                let ctx = |x| PitRoomContext {
                    seed: rooms::DEFAULT_SEED,
                    x,
                    y,
                };
                let at = x;
                let room = RoomMovement::new(ctx(x));
                let clear = |x| {
                    let ground = RoomMovement::new(ctx(x)).terrain();
                    let side = if x == at { 1. } else { -1. };
                    (0..40).all(|i| {
                        let at = [side * (12. + 0.2 * i as f32), 10.];
                        ground
                            .surface(at[0], at[1])
                            .is_some_and(|g| g.0.abs() < 0.13)
                    })
                };
                room.fenced() & 1 != 0 && clear(x) && clear(x + 1)
            })
            .expect("a wall between two fields")
    }

    #[test]
    fn a_wall_between_rooms_stops_a_walker_until_charges_open_both_halves() {
        let mut pair = Pair::new(field());
        let id = pair.player.0;
        let walk = PitInput {
            mx: 127,
            ..Default::default()
        };
        pair.rooms[0].zone_mut().place_player(id, 17., 10.);
        for _ in 0..60 {
            pair.tick(walk);
        }
        let x = pair.rooms[0].zone().players[&id].state.x;
        assert!((18.5..19.6).contains(&x), "stopped at {x}");
        assert!([0, 1]
            .map(|of| pair.half(of))
            .concat()
            .iter()
            .all(|h| h.0 == 0));
        // One demolition charge at its foot is enough for both halves.
        pair.rooms[0].zone_mut().place_player(id, 14., 10.);
        let bomb = PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO | PitInput::NO_COMP,
            ..Default::default()
        };
        assert!(bomb.bomb());
        let mut news = pair.tick(bomb);
        for _ in 0..600 {
            news += pair.tick(PitInput::default());
        }
        for of in 0..2 {
            let [here, there] = pair.half(of);
            println!("half {of}: {} voxels gone, {} bytes", here.0, here.1.len());
            assert!(here.0 > 500, "half {of} still stands");
            assert_eq!(here, there, "both know the same of half {of}");
        }
        assert!((2..80).contains(&news), "{news} messages");
        let quiet: usize = (0..60).map(|_| pair.tick(PitInput::default())).sum();
        assert_eq!(quiet, 0, "what is known already is not told again");
        // Somewhere there is a way through between the rubble.
        let through = (0..13).any(|i| {
            let y = 8.5 + 0.25 * i as f32;
            pair.rooms[0].zone_mut().place_player(id, 17.5, y);
            (0..90).any(|_| {
                pair.tick(walk);
                let player = pair.rooms[0].zone().players.get(&id);
                player.is_none_or(|p| p.leaving || p.state.x > HALF + 0.2)
            })
        });
        assert!(through, "nobody gets through the hole");
    }

    /// The arch is above head height, so both rooms have to tell of what is left of it.
    #[test]
    fn a_charge_at_a_pier_brings_down_both_halves_of_an_arch() {
        let gated = |&(x, y): &(i32, i32)| {
            let ctx = PitRoomContext {
                seed: rooms::DEFAULT_SEED,
                x,
                y,
            };
            let gate = game_sim::mobpit::boundary::gate(&ctx, 1);
            let arch = matches!(gate, Some((game_sim::mobpit::boundary::GateKind::Arch, _)));
            arch && RoomMovement::new(ctx).fenced() & 1 != 0
        };
        let rooms = (0..225).map(|i| (i % 15 - 7, i / 15 - 7));
        let mut pair = Pair::new(rooms.into_iter().find(gated).expect("an arch"));
        let id = pair.player.0;
        let gates = |pair: &Pair| {
            [0, 1].map(|of| {
                [(of, 0), (1 - of, 1)].map(|(room, half)| {
                    let zone = pair.rooms[room].zone();
                    let gate = zone.movement.walls()[half][room].gate.clone();
                    let ruin = zone.ruin.as_ref().unwrap();
                    let stands = ruin.stands().into_iter().filter(|p| gate.contains(&p.seat));
                    let stands: Vec<_> = stands.map(|p| (p.seat - gate.start, p.cells)).collect();
                    (gate.len(), stands)
                })
            })
        };
        for [(all, stands), there] in gates(&pair) {
            assert!(all > 40 && stands.len() == all);
            assert_eq!((all, stands), there);
        }
        pair.rooms[0].zone_mut().place_player(id, 14., -3.);
        let bomb = PitInput {
            buttons: PitInput::FIRE | PitInput::BED_TWO | PitInput::NO_COMP,
            ..Default::default()
        };
        pair.tick(bomb);
        for _ in 0..600 {
            pair.tick(PitInput::default());
        }
        for [(all, stands), there] in gates(&pair) {
            println!("{} of {all} stones stand", stands.len());
            assert!(stands.len() < all / 2, "{} of {all}", stands.len());
            assert_eq!((all, stands), there, "both know the same");
        }
    }

    /// Every stroke that reaches the other half is passed on to its room.
    #[test]
    fn a_blade_gets_through_both_halves() {
        let mut pair = Pair::new(field());
        let id = pair.player.0;
        pair.rooms[0].zone_mut().place_player(id, 18., 10.);
        let hew = PitInput {
            mx: 127,
            buttons: PitInput::ATTACK,
            ..Default::default()
        };
        let through = (1..=9000).find(|_| {
            pair.tick(hew);
            let player = pair.rooms[0].zone().players.get(&id);
            player.is_none_or(|p| p.leaving || p.state.x > HALF + 0.2)
        });
        println!("through after {through:?} ticks");
        assert!(through.is_some(), "never through");
    }

    #[test]
    fn a_sleeping_room_remembers_both_halves_and_old_news_mend_nothing() {
        let at = field();
        let mut pair = Pair::new(at);
        let id = pair.player.0;
        let told = |pair: &Pair| pair.half(1)[0].clone();
        pair.rooms[0].zone_mut().place_player(id, 18.8, 10.);
        let (gone, damage) = {
            let ruin = pair.rooms[1].zone_mut().ruin.as_mut().unwrap();
            ruin.blast(Killer::Nobody, [-HALF, 10., 0.8], 4.);
            for _ in 0..60 {
                pair.tick(PitInput::default());
            }
            told(&pair)
        };
        assert!(gone > 0);
        let old = WallNews {
            x: at.0 + 1,
            y: at.1,
            seed: rooms::DEFAULT_SEED,
            gone,
            damage,
        };
        let ruin = pair.rooms[1].zone_mut().ruin.as_mut().unwrap();
        ruin.blast(Killer::Nobody, [-HALF, 10., 0.8], 40.);
        for _ in 0..600 {
            pair.tick(PitInput::default());
        }
        let [here, there] = pair.half(1);
        assert!(here.0 > gone && here == there);
        pair.rooms[0].zone_mut().hear_walls(&[old]);
        assert_eq!(pair.half(1), [here.clone(), there]);
        let bytes = pair.rooms[0].hibernate_state().unwrap();
        let mut room = Pair::host(&pair.clock, &room_zone(at));
        room.restore(&bytes, "");
        let ruin = room.zone().ruin.as_ref().unwrap();
        assert_eq!(
            [ruin.wall(1, 0), ruin.wall(0, 0)],
            [here, pair.half(0)[0].clone()]
        );
        // Its colliders know the hole as well.
        let ray = |room: &ZoneHost<MobPit>, y| {
            let solids = room.zone().movement.colliders();
            let ray = Ray::new([HALF + 1.5, y, 0.9], [-1., 0., 0.], 1.4).mask(rooms::LAYER_PIECE);
            solids.raycast(&ray).is_some()
        };
        assert!(ray(&room, 16.) && !ray(&room, 10.));
    }
}
