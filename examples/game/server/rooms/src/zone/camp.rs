//! What players ask for to be built in a room, or taken down. One of these at a time is tried,
//! a little in each tick, until it is known whether all that it touches still holds.
use super::{ruin, *};
use distributed_game_world::masonry::{
    camp::{Kind, No, Trial, Unit},
    V3,
};
use game_sim::mobpit::camp::{bare, Order, Record, REACH, RECORD};
use std::collections::VecDeque;

/// How many parts stand in a room at most, and how many camps and parts it can have seen.
const STAND: usize = 200;
const CAMPS: usize = 16;
const RECORDS: usize = 1000;
/// The most pieces that a plan can have.
const SEATS: usize = 1 << 15;
/// How many orders of a player wait, and for how long (ticks).
const WAITS: usize = 4;
const PATIENCE: u64 = 150;
/// How many goes the search for the balance has in a tick.
const GOES: usize = 2;
/// How far into a body something new may reach (m).
const TOUCHES: f32 = 0.03;

type Why = &'static str;

#[derive(Clone, Copy)]
struct Wish {
    by: PlayerId,
    order: Order,
    since: u64,
}

/// What is being tried.
struct Work {
    wish: Wish,
    trial: Trial,
    /// All that is built if it holds.
    records: Vec<u8>,
    /// Where something comes or goes.
    boxes: Vec<[V3; 2]>,
}

#[derive(Default)]
pub(super) struct Camps {
    wishes: VecDeque<Wish>,
    work: Option<Work>,
}

impl Camps {
    /// Somebody wants something. Who wants too much at once is not heard.
    pub fn wish(&mut self, by: PlayerId, order: Order, since: u64) {
        if self.wishes.iter().filter(|w| w.by == by).count() < WAITS {
            self.wishes.push_back(Wish { by, order, since });
        }
    }
}

fn says(ctx: &mut Ctx<'_, MobPit>, to: PlayerId, message: Why) {
    let message = message.into();
    ctx.send(to, &PitEvent::Activity { message });
}

impl MobPit {
    /// Somebody builds in a room without any building.
    pub(super) fn ground_for_camps(&mut self) -> &mut ruin::Ruin {
        let walls = self.movement.walls();
        self.ruin
            .get_or_insert_with(|| ruin::Ruin::new(&bare(), walls))
    }

    /// Go on with what somebody asked for.
    pub(super) fn step_camps(&mut self, ctx: &mut Ctx<'_, Self>) {
        if self.camps.work.is_none() && self.camps.wishes.is_empty() {
            return;
        }
        if !self.ground_for_camps().rests() {
            // What was tried is not what stands now.
            let again = self.camps.work.take().map(|work| work.wish);
            again
                .into_iter()
                .for_each(|w| self.camps.wishes.push_front(w));
            let tick = ctx.tick();
            self.camps.wishes.retain(|wish| {
                let stays = wish.since + PATIENCE > tick;
                if !stays {
                    says(ctx, wish.by, "Wait until nothing moves there");
                }
                stays
            });
            return;
        }
        let begun = match self.camps.work.take() {
            Some(work) => Ok(work),
            None => match self.camps.wishes.pop_front() {
                Some(wish) => self.begin(ctx, wish).map_err(|no| (wish, no)),
                None => return,
            },
        };
        let tried = begun.and_then(|mut work| {
            for _ in 0..GOES {
                match work.trial.holds() {
                    Ok(true) => return Ok((work, true)),
                    Ok(false) => {}
                    Err(_) => {
                        return Err((
                            work.wish,
                            match work.wish.order {
                                Order::Build(_) => "That would not hold without more below it",
                                Order::Take { .. } => "What it carries would come down",
                            },
                        ))
                    }
                }
            }
            Ok((work, false))
        });
        let done = match tried {
            Ok((work, true)) => self.change(work),
            Ok((work, false)) => {
                self.camps.work = Some(work);
                Ok(())
            }
            Err(no) => Err(no),
        };
        if let Err((wish, no)) = done {
            says(ctx, wish.by, no);
        }
    }

    /// Whether that can be there at all.
    fn begin(&self, ctx: &Ctx<'_, Self>, wish: Wish) -> Result<Work, Why> {
        let Some(ruin) = &self.ruin else {
            return Err("Nobody builds here");
        };
        let player = self.players.get(&wish.by).filter(|p| {
            let stands = p.state.drive == 0 && p.dead_until.is_none() && !p.leaving;
            stands && p.state.travel & rooms::living::MODE == rooms::living::FOOT
        });
        let player = player.ok_or("Stand on your feet to build")?;
        let eye = [player.state.x, player.state.y, player.state.z + EYE_HEIGHT];
        let (mut plan, mut built) = (ruin.plan().clone(), ruin.built().clone());
        let mut records = built.records().to_vec();
        let far = |plan: &distributed_game_world::masonry::Plan, frame: u16, unit: &Unit| {
            let at = plan.frames[usize::from(frame)].place(unit.middle());
            let off = (0..3).map(|k| (at[k] - eye[k]).powi(2)).sum::<f32>().sqrt();
            off > REACH + 1.
        };
        let standing = ruin.standing();
        let loose = |no| match (no, wish.order) {
            (No::Loose, Order::Build(_)) => "It has nothing to hold on to",
            (No::Loose, _) => "Other parts hang on it",
            _ => "Something is in the way",
        };
        let (camp, unit) = match wish.order {
            Order::Take { camp, unit } => {
                let frame = built.frame(camp).ok_or("Nothing stands there")?;
                let gone = built.takes(&standing.pieces, camp, &unit);
                let gone = gone.ok_or("Nothing stands there")?;
                if far(&plan, frame, &unit) {
                    return Err("Too far away");
                }
                let number = built.number(camp, &unit).ok_or("Nothing stands there")?;
                records.extend(Record::Gone(number).write());
                let boxes = gone
                    .iter()
                    .map(|&seat| plan.box_of(&plan.seats[usize::from(seat)]));
                return Ok(Work {
                    boxes: boxes.collect(),
                    trial: Trial::without(&plan, standing, unit, &gone).map_err(loose)?,
                    wish,
                    records,
                });
            }
            Order::Build(Record::Part { camp, unit }) => (camp, unit),
            Order::Build(camp) => {
                if built.camps() >= CAMPS {
                    return Err("There are enough camps here");
                }
                records.extend(camp.write());
                built.learn(&mut plan, &records);
                let first = Unit {
                    kind: Kind::Foundation,
                    at: [0; 3],
                    turn: 0,
                    own: 0,
                };
                (built.camps() as u8 - 1, first)
            }
        };
        let frame = built.frame(camp).ok_or("Nothing stands there")?;
        if !unit.belongs() {
            return Err("No camp reaches that far");
        }
        if far(&plan, frame, &unit) {
            return Err("Too far away");
        }
        let full = built.standing(&standing.pieces).count() >= STAND;
        if full || records.len() >= RECORDS * RECORD {
            return Err("No more fits into this area");
        }
        let trial = Trial::new(&plan, standing, frame, unit).map_err(loose)?;
        if trial.plan.seats.len() >= SEATS {
            return Err("No more fits into this area");
        }
        let unit = trial.unit;
        let new = (frame, &unit, trial.first);
        if let Some(no) = self.movement.refuses(ctx.colliders(), &trial.plan, new) {
            return Err(no.why());
        }
        let boxes = trial.plan.seats[trial.first..].iter();
        let boxes: Vec<_> = boxes.map(|seat| trial.plan.box_of(seat)).collect();
        if ruin.blocked(&boxes) {
            return Err("Something heavy lies there");
        }
        records.extend(Record::Part { camp, unit }.write());
        Ok(Work {
            wish,
            trial,
            records,
            boxes,
        })
    }

    /// Mobs go aside for what comes into those boxes. Players do not.
    fn make_way(&mut self, boxes: &[[V3; 2]]) -> bool {
        let meets = |body: &ruin::Body| {
            let [lo, hi] = body.bounds();
            let into =
                |[a, b]: &[V3; 2]| (0..3).all(|k| a[k] + TOUCHES < hi[k] && lo[k] + TOUCHES < b[k]);
            boxes.iter().any(into)
        };
        let ground = self.movement.ground();
        let aside = |body: &ruin::Body| {
            let ruin::Who::Mob(mob) = body.who else {
                return None;
            };
            let [x, y, feet] = body.feet;
            let (radius, height) = (body.radius, body.height);
            (1..=10)
                .flat_map(|far| (0..16).map(move |way| (far, way)))
                .find_map(|(far, way)| {
                    let (sin, cos) = (way as f32 * std::f32::consts::TAU / 16.).sin_cos();
                    let far = 0.4 * far as f32;
                    let to = [x + far * cos, y + far * sin];
                    // Not through a wall.
                    let [x, y] = self.movement.tread_at([x, y], to, radius, feet, height);
                    let feet = [x, y, mob_floor(ground, [x, y], feet)];
                    let there = ruin::Body { feet, ..*body };
                    (!meets(&there)).then_some((mob, [x, y]))
                })
        };
        let bodies = self.bodies();
        let moves = bodies.iter().filter(|body| meets(body)).map(aside);
        let Some(moves) = moves.collect::<Option<Vec<_>>>() else {
            return false;
        };
        for (mob, [x, y]) in moves {
            let mob = &mut self.mobs[mob];
            (mob.x, mob.y) = (x, y);
            mob.refresh_support(&self.landscape, self.movement.ground());
        }
        true
    }

    /// It holds.
    fn change(&mut self, work: Work) -> Result<(), (Wish, Why)> {
        if let Order::Build(_) = work.wish.order {
            if !self.make_way(&work.boxes) {
                return Err((work.wish, "Somebody stands there"));
            }
        }
        let ruin = self.ground_for_camps();
        ruin.change(work.trial, &work.records, &work.boxes);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{
        protocol::{ClientMirror, ServerMessage},
        schema::FieldValue,
        ClientId, GameEvent, GameInput, HostConfig, ManualClock, Outbound, Role, TicketClaims,
        ZoneHost,
    };
    use distributed_game_world::masonry::{wire, Plan};
    use game_sim::mobpit::{camp::Look, ruin::PiecesReport, RoomMovement};
    use std::{sync::Arc, time::Duration};

    /// What somebody's page knows of the room.
    struct Page {
        client: ClientId,
        player: PlayerId,
        mirror: ClientMirror,
        room: RoomMovement,
        plan: Plan,
        standing: Vec<distributed_game_world::masonry::Piece>,
        said: Vec<String>,
        seq: u32,
    }

    struct Site {
        clock: ManualClock,
        host: ZoneHost<MobPit>,
        pages: Vec<Page>,
    }

    impl Site {
        fn new(zone: &str) -> Self {
            let clock = ManualClock::new().with_unix_origin_ms(1_798_011_322_000);
            Self {
                host: Self::host(zone, &clock),
                clock,
                pages: Vec::new(),
            }
        }

        fn host(zone: &str, clock: &ManualClock) -> ZoneHost<MobPit> {
            let config = RoomConfig::for_zone(zone, rooms::DEFAULT_SEED).unwrap();
            ZoneHost::new(zone, HostConfig::default(), Arc::new(clock.clone()), config)
        }

        fn joins(&mut self, name: &str) -> usize {
            let claims = TicketClaims::new(name, self.host.zone_id(), u64::MAX, name, Role::Player);
            let joined = self.host.join(&claims, 0, "").unwrap();
            let distributed_game::Viewer::Player(player) = joined.viewer else {
                panic!("a player");
            };
            let room = self.host.zone().room;
            self.pages.push(Page {
                client: joined.client,
                player,
                mirror: ClientMirror::new(),
                room: RoomMovement::new(PitRoomContext {
                    seed: room.seed,
                    x: room.room.0,
                    y: room.room.1,
                }),
                plan: bare(),
                standing: Vec::new(),
                said: Vec::new(),
                seq: 0,
            });
            self.waits(10);
            self.pages.len() - 1
        }

        fn waits(&mut self, ticks: usize) {
            for _ in 0..ticks {
                for page in &mut self.pages {
                    page.seq += 1;
                    let input = PitInput::default().to_payload();
                    self.host
                        .push_input(page.client, page.seq, page.seq, &input);
                }
                self.tick();
            }
        }

        fn tick(&mut self) {
            self.clock.advance(Duration::from_micros(33_334));
            self.host.advance();
            for outbound in self.host.drain_outbound() {
                let Outbound::Frame { client, frame } = outbound else {
                    continue;
                };
                let Some(page) = self.pages.iter_mut().find(|p| p.client == client) else {
                    continue;
                };
                if let ServerMessage::Event { type_id, payload } =
                    page.mirror.apply(&frame).unwrap()
                {
                    let event = PitEvent::decode_event(type_id, &payload).unwrap();
                    if let Some(PitEvent::Activity { message }) = event {
                        page.said.push(message);
                    }
                }
            }
            for page in &mut self.pages {
                page.hears();
            }
        }

        /// One asks for something, until the room has dealt with that. What it says to it.
        fn asks(&mut self, who: usize, order: Order) -> Vec<String> {
            let page = &mut self.pages[who];
            page.said.clear();
            page.seq += 1;
            let input = order.input().to_payload();
            self.host
                .push_input(page.client, page.seq, page.seq, &input);
            for _ in 0..400 {
                self.tick();
                let camps = &self.host.zone().camps;
                if camps.work.is_none() && camps.wishes.is_empty() {
                    break;
                }
            }
            self.waits(3);
            self.pages[who].said.clone()
        }

        fn stands(&mut self, who: usize, [x, y]: [f32; 2]) {
            let player = self.pages[who].player;
            self.host.zone_mut().place_player(player, x, y);
            self.waits(3);
        }

        /// On a platform.
        fn mounts(&mut self, who: usize, [x, y, top]: V3) {
            self.stands(who, [x, y]);
            let player = self.pages[who].player;
            let state = &mut self.host.zone_mut().players.get_mut(&player).unwrap().state;
            (state.z, state.air) = (top, 0);
            self.waits(3);
        }

        /// Everybody leaves, and the room sleeps and wakes up.
        fn sleeps(&mut self) {
            let bytes = self.host.hibernate_state().unwrap();
            self.pages.clear();
            self.host = Self::host(self.host.zone_id(), &self.clock);
            self.host.restore(&bytes, "");
        }

        /// Where all that stands is, how much of it, and what holds it.
        fn seen(&mut self) -> (Vec<String>, usize) {
            // Nothing goes on in a room without anybody.
            if self.pages.is_empty() {
                self.joins("watcher");
            }
            for _ in 0..200 {
                self.waits(10);
                if self.host.zone().ruin.as_ref().unwrap().rests() {
                    break;
                }
            }
            let ruin = self.host.zone().ruin.as_ref().unwrap();
            assert!(ruin.rests(), "it finds no rest");
            let standing = ruin.standing();
            let pieces = standing.pieces.iter().map(|p| {
                let seat = p.seat(ruin.plan());
                let at = ruin.plan().box_of(seat);
                format!("{at:?} {:?} {}", seat.material, p.cells.count())
            });
            let mut pieces: Vec<_> = pieces.collect();
            pieces.sort();
            (pieces, standing.joints.len())
        }

        /// How many pieces stand of what was built.
        fn pieces(&self) -> usize {
            let ruin = self.host.zone().ruin.as_ref().unwrap();
            let first = ruin.built().parts()[0].seats.start;
            let all = ruin.standing().pieces.iter();
            all.filter(|p| p.seat >= first).count()
        }

        /// What one builds who looks from where they stand at a place.
        fn looks(&self, who: usize, at: V3, kind: Kind) -> Option<Order> {
            let (page, look) = (&self.pages[who], self.look(who, at));
            let ground = |x, y| Some(page.room.ground().terrain()?.height_at([x, y])?.0);
            look.build(
                &page.plan,
                page.room.built(),
                &page.standing,
                kind,
                0,
                ground,
            )
        }

        fn look(&self, who: usize, at: V3) -> Look {
            let state = self.host.zone().players[&self.pages[who].player].state;
            let eye = [state.x, state.y, state.z + EYE_HEIGHT];
            let way: V3 = std::array::from_fn(|k| at[k] - eye[k]);
            let long = way.iter().map(|v| v * v).sum::<f32>().sqrt();
            Look {
                eye,
                way: way.map(|v| v / long),
            }
        }

        /// The middle of a place where a platform can be, and how high its top is there.
        fn founds(&mut self, who: usize) -> V3 {
            let places = (-12..=12).flat_map(|x| (-12..=12).map(move |y| [x, y]));
            for at in places {
                let [x, y] = at.map(|v| v as f32);
                self.stands(who, [x, y - 4.]);
                let low = self.host.zone().movement.ground().terrain().unwrap();
                let low = low.height_at([x, y]).unwrap().0;
                let order = self.looks(who, [x, y, low], Kind::Foundation).unwrap();
                if self.asks(who, order).is_empty() {
                    let zone = self.host.zone();
                    let built = zone.movement.built();
                    let frame = built.frame(built.camps() as u8 - 1).unwrap();
                    let plan = zone.movement.ruin().unwrap();
                    let [_, _, top] = plan.frames[usize::from(frame)].place([1.22, 1.22, 1.78]);
                    return [x, y, top];
                }
            }
            panic!("no place to build");
        }
    }

    impl Page {
        fn all(&self, kind: u16) -> Vec<Vec<u8>> {
            let of = self.mirror.entities.values().filter(|e| e.kind == kind);
            let bytes = of.filter_map(|e| match e.fields.as_slice() {
                [FieldValue::Bytes(data)] => Some(data.clone()),
                _ => None,
            });
            bytes.collect()
        }

        /// As `pieces.ts` does it.
        fn hears(&mut self) {
            let report = PiecesReport {
                damage: self.all(11).concat(),
                built: self.all(12).concat(),
                ..PiecesReport::default()
            };
            let damage = report.damage.clone();
            self.room.tell(&report);
            self.plan = self.room.ruin().cloned().unwrap_or_else(bare);
            self.standing = wire::unpack_damage(&self.plan, &damage);
        }

        fn sees(&self, zone: &MobPit) -> bool {
            self.room.built().records() == zone.movement.built().records()
                && self.room.colliders() == zone.movement.colliders()
        }
    }

    fn same((was, held): &(Vec<String>, usize), (is, holds): &(Vec<String>, usize)) {
        let only = |a: &[String], b: &[String]| -> Vec<String> {
            a.iter().filter(|p| !b.contains(p)).cloned().collect()
        };
        assert_eq!((only(was, is), only(is, was)), (vec![], vec![]));
        assert_eq!((was.len(), held), (is.len(), holds));
    }

    #[test]
    fn two_build_a_hut_that_outlasts_a_sleep() {
        for zone in ["pit.0.-1", "pit.1.2"] {
            let mut site = Site::new(zone);
            let first = site.joins("mason");
            let [x, y, top] = site.founds(first);
            let second = site.joins("carpenter");
            assert_eq!(site.pages[second].room.built().parts().len(), 1);
            site.mounts(first, [x, y, top]);
            site.stands(second, [x, y - 5.]);
            let state = site.host.zone().players[&site.pages[first].player].state;
            assert!((state.z - top).abs() < 0.02, "{state:?} on {top}");
            for (who, kind, at) in [
                (first, Kind::Wall, [x - 1.22, y, top + 1.2]),
                (second, Kind::Door, [x, y - 1.22, top + 1.2]),
                (first, Kind::Window, [x, y + 1.22, top + 1.2]),
                (first, Kind::Wall, [x + 1.22, y, top + 1.2]),
                (first, Kind::Floor, [x, y, top + 2.7]),
            ] {
                let order = site.looks(who, at, kind).expect("it fits");
                assert!(site.asks(who, order).is_empty(), "{zone} {kind:?}");
                for page in &site.pages {
                    assert!(page.sees(site.host.zone()), "{zone} {kind:?}");
                }
            }
            assert_eq!(site.host.zone().movement.built().parts().len(), 6);
            // Nobody walks through the wall, and the roof is over them.
            let solids = site.host.zone().movement.colliders();
            let blocked = walled(&solids, [x, y, top + 1.], [x + 2.5, y, top + 1.]);
            assert!(blocked && !walled(&solids, [x, y, top + 1.], [x, y - 2.5, top + 1.]));
            // Nobody takes away what others need, or what is not there.
            let floor = site.look(first, [x, y, top]);
            let page = &site.pages[first];
            let take = floor.take(&page.plan, page.room.built(), &page.standing);
            let said = site.asks(first, take.unwrap());
            assert_eq!(said, ["Other parts hang on it"]);
            // It is all there after a sleep.
            let bytes = site.host.hibernate_state().unwrap();
            let mut woken = Site::new(zone);
            woken.host.restore(&bytes, "");

            let (was, is) = (&site.host.zone().movement, &woken.host.zone().movement);
            assert_eq!(was.built().records(), is.built().records());
            assert!(was.colliders() == is.colliders());
            // Somebody takes the roof off, with the other one below it.
            let third = woken.joins("roofer");
            assert!(woken.pages[third].sees(woken.host.zone()));
            woken.stands(third, [x, y - 4.]);
            let look = woken.look(third, [x, y, top + 2.6]);
            let page = &woken.pages[third];
            let take = look.take(&page.plan, page.room.built(), &page.standing);
            let take = take.unwrap();
            assert!(matches!(take, Order::Take { unit, .. } if unit.kind == Kind::Floor));
            assert!(woken.asks(third, take).is_empty());
            let gone = woken.asks(third, take);
            assert_eq!(gone, ["Nothing stands there"]);
            assert!(woken.pages[third].sees(woken.host.zone()));
            let standing = woken.host.zone().ruin.as_ref().unwrap();
            let there = standing
                .built()
                .standing(&standing.standing().pieces)
                .count();
            assert_eq!(there, 5);
            // It forgets what is gone while it sleeps, and nothing else.
            let was = woken.seen();
            let listed = woken.host.zone().movement.built().records().len();
            woken.sleeps();
            same(&was, &woken.seen());
            let records = woken.host.zone().movement.built().records();
            assert!(records.len() < listed && records.len() >= 6 * RECORD);
            let last = woken.joins("thatcher");
            assert!(woken.pages[last].sees(woken.host.zone()));
            woken.mounts(last, [x, y, top]);
            let roof = woken.looks(last, [x, y, top + 2.7], Kind::Floor).unwrap();
            assert!(woken.asks(last, roof).is_empty());
        }
    }

    #[test]
    fn nothing_is_built_into_somebody_or_out_of_reach() {
        let mut site = Site::new("pit.0.-1");
        let who = site.joins("mason");
        let [x, y, top] = site.founds(who);
        site.mounts(who, [x, y, top]);
        let wall = site
            .looks(who, [x + 1.22, y, top + 1.2], Kind::Wall)
            .unwrap();
        // A player stands in the way.
        let other = site.joins("idler");
        site.mounts(other, [x + 1.2, y, top]);
        assert_eq!(site.asks(who, wall), ["Somebody stands there"]);
        // A mob goes aside.
        site.stands(other, [x - 9., y]);
        site.host.zone_mut().place_mob(1, x + 1.2, y);
        assert!(site.asks(who, wall).is_empty());
        let zone = site.host.zone();
        let mob = &zone.mobs[0];
        let off = (mob.x - x - 1.2).hypot(mob.y - y);
        assert!((0.3..4.).contains(&off), "it went {off} m");
        let inside = zone
            .bodies()
            .into_iter()
            .find(|b| matches!(b.who, ruin::Who::Mob(0)));
        let [lo, hi] = inside.unwrap().bounds();
        let middle = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])];
        let solids = zone.movement.ground();
        assert!(!solids.overlaps(middle, 0.2, [lo[2] + 0.5, hi[2]], LAYER_PIECE));
        site.stands(who, [x + 12., y]);
        assert_eq!(site.asks(who, wall), ["Too far away"]);
        site.mounts(who, [x, y, top]);
        let lost = Order::Build(Record::Part {
            camp: 7,
            unit: Unit {
                kind: Kind::Wall,
                at: [0; 3],
                turn: 1,
                own: 0,
            },
        });
        assert_eq!(site.asks(who, lost), ["Nothing stands there"]);
        let mad = Order::Build(Record::Part {
            camp: 0,
            unit: Unit {
                kind: Kind::Wall,
                at: [127, -128, 90],
                turn: 1,
                own: 0,
            },
        });
        assert_eq!(site.asks(who, mad), ["No camp reaches that far"]);
        assert_eq!(site.asks(who, wall), ["Something is in the way"]);
        let parts = site.host.zone().movement.built().parts().len();
        assert_eq!(parts, 2);
    }

    #[test]
    fn nobody_arrives_inside_of_what_was_built() {
        let room = RoomMovement::new(PitRoomContext {
            seed: rooms::DEFAULT_SEED,
            x: 0,
            y: 0,
        });
        let arrives = |room: &RoomMovement, id| {
            let s = spawn_state(PlayerId(id), &room.colliders(), (0, 0));
            [s.x, s.y, s.z]
        };
        for id in 1000..1006 {
            let [x, y, z] = arrives(&room, id);
            let mut built = RoomMovement::new(PitRoomContext {
                seed: rooms::DEFAULT_SEED,
                x: 0,
                y: 0,
            });
            let camp = Record::camp([x - 1.22, y - 1.22, z - 1.45]).write();
            let first = Unit {
                kind: Kind::Foundation,
                at: [0; 3],
                turn: 0,
                own: 0xf0f,
            };
            let part = Record::Part {
                camp: 0,
                unit: first,
            };
            built.tell(&PiecesReport {
                built: [camp, part.write()].concat(),
                ..PiecesReport::default()
            });
            let [x1, y1, z1] = arrives(&built, id);
            assert!((x1 - x).hypot(y1 - y) > 1.2, "{id}");
            let solids = built.colliders();
            assert!(!solids.overlaps([x1, y1], 0.3, [z1 + 0.1, z1 + 1.7], LAYER_PIECE));
        }
    }

    #[test]
    fn a_charge_breaks_what_was_built() {
        let mut site = Site::new("pit.0.-1");
        let who = site.joins("mason");
        let [x, y, top] = site.founds(who);
        site.mounts(who, [x, y, top]);
        for (kind, at) in [
            (Kind::Wall, [x + 1.22, y, top + 1.2]),
            (Kind::Wall, [x - 1.22, y, top + 1.2]),
            (Kind::Floor, [x, y, top + 2.7]),
        ] {
            let order = site.looks(who, at, kind).unwrap();
            assert!(site.asks(who, order).is_empty());
        }
        let stood = site.pieces();
        site.stands(who, [x, y - 10.]);
        let ruin = site.host.zone_mut().ruin.as_mut().unwrap();
        ruin.blast(Killer::Nobody, [x + 2., y, top + 0.5], 12.);
        site.waits(600);
        let left = site.pieces();
        println!("{left} of {stood} pieces");
        assert!(left < stood * 4 / 5);
        // Who comes later sees the same.
        let late = site.joins("witness");
        let page = &site.pages[late];
        let ruin = site.host.zone().ruin.as_ref().unwrap();
        assert_eq!(page.standing.len(), ruin.stands().len());
        assert_eq!(page.plan, *site.host.zone().movement.ruin().unwrap());
        let was = site.seen();
        site.sleeps();
        same(&was, &site.seen());
    }
}
