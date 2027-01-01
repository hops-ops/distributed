//! Root motion for one street action. The world always owns both bodies.
//! A short replay gives viewers exactly the same grip, hit-stop, landing
//! and recovery as the simulation. No player controls a position or damage.
use super::*;
use game_sim::mobpit::{
    fight::{released_knockdown, Playback},
    sparring::{Bout, ResultKind, DOWN, EVADE, GUARD, LEFT, RIGHT, UP},
};
use std::{
    collections::VecDeque,
    f32::consts::{FRAC_PI_2, PI},
};

fn lane_at(run: Clothesline, to: [f32; 3], yaw: f32, age: u16) -> [[f32; 3]; 2] {
    let (s, c) = yaw.sin_cos();
    run.positions(f64::from(age)).map(|[x, z]| {
        [
            to[0] + c * z as f32 - s * x as f32,
            to[1] + s * z as f32 + c * x as f32,
            to[2],
        ]
    })
}

/// Try the natural passing side first. Check the whole path and the
/// space for the falling pedestrian before ever moving either root.
pub(super) fn lane(
    from: [f32; 3],
    [vx, vy]: [f32; 2],
    floor: &Footing<'_>,
    to: [f32; 3],
    gap: f32,
    yaw: f32,
) -> Option<Clothesline> {
    let (s, c) = yaw.sin_cos();
    if vx * c + vy * s < 2.85 {
        return None;
    }
    let left = vy * c - vx * s >= 0.;
    for side in [left, !left] {
        let run = Clothesline::new((gap * 1000.).round() as u16, side)?;
        // The runner veers to one side and the pedestrian falls away
        // from them. Check the head and shoulders on that side as well.
        let [_, fall] = lane_at(run, to, yaw, Clothesline::RELEASE);
        let head = [fall[0] + 1.06 * c, fall[1] + 1.06 * s, fall[2]];
        if !floor.connect(fall, head, 0.35) {
            continue;
        }
        let mut prev = from;
        if [3, 6, 9, 12, Clothesline::RELEASE].into_iter().all(|t| {
            let [a, b] = lane_at(run, to, yaw, t);
            let clear = floor.connect(prev, a, RADIUS + 0.03) && floor.connect(to, b, RADIUS);
            prev = a;
            clear
        }) {
            return Some(run);
        }
    }
    None
}

pub(super) struct Motion {
    pub id: u16,
    pub mobile: bool,
    pub bout: Bout,
    pub playback: Playback,
    pub player: [f32; 3],
    pub yaw: f32,
    origin: [f32; 3],
    aim: Option<f32>,
    turn: f32,
    last_input: u64,
    pub opener: Option<u16>,
    pressed: u16,
    held: u16,
    pending_hook: bool,
    inputs: VecDeque<(u16, f32)>,
}

impl Motion {
    pub fn new(id: u16, tick: u64, player: [f32; 3], yaw: f32, bout: Bout, keys: u16) -> Self {
        let offset = bout.run.map_or_else(
            || -bout.players[0].x as f32 * 0.001,
            |run| -run.positions(0.)[0][1] as f32,
        );
        Self {
            id,
            mobile: bout.players[1].action != Action::Ready,
            player,
            yaw,
            aim: None,
            turn: 0.,
            origin: [
                player[0] + yaw.cos() * offset,
                player[1] + yaw.sin() * offset,
                player[2],
            ],
            playback: Playback::new(&bout),
            bout,
            last_input: tick,
            opener: None,
            pressed: keys,
            held: 0,
            pending_hook: false,
            inputs: if keys == 0 {
                VecDeque::new()
            } else {
                VecDeque::from([(keys, yaw)])
            },
        }
    }

    pub fn follow(&mut self, tick: u64, keys: u16, yaw: f32) {
        // The second press may be the same button (two jabs or a
        // double-tap whip). Carry a release even in a batched arrival.
        self.receive(tick, 0, yaw);
        self.receive(tick, keys, yaw);
    }

    pub fn receive(&mut self, tick: u64, keys: u16, yaw: f32) {
        self.opener = None;
        self.last_input = tick;
        // A network gap or a synthetic release in the animation cannot
        // turn a physically held button into a second press.
        let previous = std::mem::replace(&mut self.pressed, keys);
        let keys = keys & !(previous & (ATTACK | EVADE));
        if self.inputs.back().is_some_and(|&(last, _)| last == keys) {
            return;
        }
        if self.inputs.len() == 5 {
            self.inputs.pop_front();
        }
        self.inputs.push_back((keys, yaw));
    }

    // Three rapid taps can all arrive while closing the distance. Keep at
    // most one extra light until the cross connects. Movement, defense or
    // any replacement attack wins. Only the actual press enters playback.
    fn punches(&mut self, keys: u16) -> u16 {
        let me = &self.bout.players[0];
        if keys & (ATTACK | MODIFIER | GUARD | EVADE) == LIGHT && me.cross_queued() {
            self.pending_hook = true;
            return keys & !LIGHT;
        }
        if self.pending_hook {
            if !matches!(me.action, Action::Jab | Action::Cross)
                || keys & (ATTACK | GUARD | EVADE) != 0
                || self.pressed & (LEFT | RIGHT | UP | DOWN) != 0
            {
                self.pending_hook = false;
            } else if me.action == Action::Cross && me.resolved() && self.bout.hit_stop == 0 {
                self.pending_hook = false;
                return LIGHT;
            }
        }
        keys
    }

    fn next(&mut self, tick: u64) -> u16 {
        // On reaching, release the first grab for a tick. Even a very
        // early double-tap then queues an Irish whip on the second edge.
        let action = self.bout.players[0].action;
        if action == Action::Reach
            && self.bout.players[0].age == 0
            && self.inputs.front().is_some_and(|&(k, _)| k & ATTACK != 0)
        {
            self.held = 0;
            return 0;
        }
        let Some((mut keys, aim)) = self.inputs.pop_front() else {
            return if tick.saturating_sub(self.last_input) < 4 {
                self.held
            } else {
                0
            };
        };
        self.held = keys & GUARD;
        // Outside a grip the stick belongs to world locomotion, not
        // forward/back buttons on the temporary animation axis.
        if matches!(action, Action::Reach | Action::Clinch) {
            if keys & GRAB != 0 && keys & (LEFT | RIGHT | UP | DOWN) != 0 {
                let delta = wrap(aim - self.yaw);
                self.aim.get_or_insert(aim);
                keys &= !(LEFT | RIGHT | UP | DOWN);
                keys |= if delta.abs() > FRAC_PI_2 { LEFT } else { RIGHT };
            } else if keys & ATTACK != 0 {
                // The first follow-up owns the turn, even when a second
                // press arrives before the hands close. A hip toss sends
                // the receiver behind us, a slam or reap in front of us.
                let side = match keys & (LEFT | RIGHT) {
                    LEFT => 1.,
                    RIGHT => -1.,
                    _ => 0.,
                };
                if keys & (LIGHT | HEAVY | UP | DOWN) == (LIGHT | DOWN) && side == 0. {
                    keys |= MODIFIER;
                }
                let turn = if keys & MODIFIER != 0 {
                    0.
                } else if keys & HEAVY != 0 {
                    side * 1.12
                } else {
                    -side * 1.12
                };
                self.aim.get_or_insert(self.yaw + turn);
            }
        } else if self.bout.exchange.is_none() {
            keys &= !(LEFT | RIGHT | UP | DOWN);
        }
        keys
    }

    fn at(&self, offset: i32, yaw: f32) -> [f32; 3] {
        let [x, y, z] = self.origin;
        let along = offset as f32 * 0.001;
        [x + yaw.cos() * along, y + yaw.sin() * along, z]
    }

    pub(super) fn span(&self) -> [[f32; 3]; 2] {
        if let Some(run) = self.bout.run {
            return [
                self.player,
                lane_at(run, self.origin, self.yaw, Clothesline::RELEASE)[0],
            ];
        }
        self.bout
            .occupied()
            .map(|mm| self.at(mm, self.yaw + self.turn))
    }

    fn sweeps(&self, yaw: f32) -> impl Iterator<Item = (crowd::Span, f32)> {
        let pair = self.bout.exchange;
        let [x, y, z] = self.at(pair.map_or(0, |p| p.center), yaw);
        let (s, c) = yaw.sin_cos();
        let sign = pair.map_or(1., |p| p.sign as f32);
        let point = move |[left, forward]: [f32; 2]| {
            [
                x + sign * (c * forward - s * left),
                y + sign * (s * forward + c * left),
                z,
            ]
        };
        let space = game_sim::mobpit::fight::throw_space(pair.map_or(Action::Ready, |p| p.action));
        space
            .iter()
            .map(move |s| (crowd::Span(point(s.a), point(s.b)), s.radius))
    }

    pub(super) fn reserve(&self, owner: PlayerId, reserved: &mut Vec<crowd::Reserved>) {
        let [a, b] = self.span();
        reserved.push(crowd::Reserved {
            owner,
            path: crowd::Span(a, b),
            radius: 0.38,
        });
        reserved.extend(
            self.sweeps(self.yaw + self.turn)
                .map(|(path, radius)| crowd::Reserved {
                    owner,
                    path,
                    radius,
                }),
        );
    }

    /// Only the requested throw needs a landing. Keep a modest pivot
    /// available on a cluttered sidewalk, never throw through a car or wall.
    fn landing(&mut self, floor: &Footing<'_>) -> bool {
        let Some(pair) = self.bout.exchange else {
            return true;
        };
        if pair.age != 0 || pair.action == Action::Clinch {
            return true;
        }
        let [lo, hi] = self.bout.occupied();
        let requested = self.aim.take().unwrap_or(self.yaw);
        let desired = match pair.action {
            Action::Whip => {
                wrap(requested - self.yaw - if pair.whip_direction < 0 { PI } else { 0. })
            }
            Action::Hip | Action::Reap | Action::Slam if pair.lead == 0 && !pair.counter => {
                wrap(requested - self.yaw)
            }
            _ => 0.,
        };
        for correction in [0., 0.27, -0.27, 0.52, -0.52, 0.87, -0.87, 1.15, -1.15] {
            let turn = desired + correction;
            if turn.abs() > FRAC_PI_2 + 0.001 {
                continue;
            }
            let yaw = self.yaw + turn;
            if floor.throw_clear(self.at(lo, yaw), self.at(hi, yaw), 0.38)
                && self
                    .sweeps(yaw)
                    .all(|(path, radius)| floor.throw_clear(path.0, path.1, radius))
            {
                self.turn = turn;
                return true;
            }
        }
        false
    }

    // A pedestrian commits to an attack heading. Until contact the
    // defending player can keep walking, sidestep, jump or run away.
    // Rebase the replay once at actual contact or a defensive input.
    fn windup(&mut self, floor: &Footing<'_>, p: &mut Player, r: &Resident, keys: u16) {
        let enemy = self.bout.players[1];
        let contact = !enemy.resolved() && enemy.action.contact() == Some(enemy.age + 1);
        let responding = keys & (ATTACK | GUARD | EVADE) != 0;
        if !contact && !responding {
            return;
        }
        let from = position(p);
        let gap = distance(from, r.at);
        let yaw = (r.at[1] - from[1]).atan2(r.at[0] - from[0]);
        let close = available(p) && gap <= 1.38 && floor.connect(from, r.at, 0.22);
        // A rear grab has to reach a retreating shoulder. At the edge
        // of the forward grab lunge the runner has already passed it.
        let away = -p.state.vx * yaw.cos() - p.state.vy * yaw.sin();
        let slipped = enemy.action == Action::Reach && gap > 0.96 && away > 1.6;
        let hit = close
            && !slipped
            && gap <= enemy.action.reach() as f32 * 0.001
            && wrap(yaw - self.yaw).cos() > 0.57;
        if contact && !hit {
            self.bout.missed_in_world();
        }
        if close && (responding || contact && hit) {
            self.mobile = false;
            self.yaw = yaw;
            self.player = from;
            let x = enemy.x - (gap * 1000.).round().max(885.) as i32;
            self.bout.players[0].x = x;
            let offset = x as f32 * 0.001;
            self.origin = [
                from[0] - offset * yaw.cos(),
                from[1] - offset * yaw.sin(),
                from[2],
            ];
            p.state.vx = 0.;
            p.state.vy = 0.;
            p.state.buf = 0;
        }
        if contact || !self.mobile {
            self.playback = Playback::new(&self.bout);
        }
    }

    fn place(&mut self, floor: &Footing<'_>, p: &mut Player, r: &mut Resident) -> bool {
        let step = self.turn.clamp(-0.115, 0.115);
        self.turn -= step;
        self.yaw = wrap(self.yaw + step);
        let [a, b] = if let Some(run) = self.bout.run {
            lane_at(run, self.origin, self.yaw, self.bout.players[0].age)
        } else {
            self.bout.room_positions().map(|x| self.at(x, self.yaw))
        };
        if self.mobile {
            self.player = position(p);
            let Some(next) = floor.sweep(r.at, [b[0], b[1]], RADIUS) else {
                return false;
            };
            r.at = next;
            r.face = wrap(self.yaw + PI);
            return true;
        }
        let Some(me) = floor.sweep(self.player, [a[0], a[1]], RADIUS) else {
            return false;
        };
        let Some(other) = floor.sweep(r.at, [b[0], b[1]], RADIUS) else {
            return false;
        };
        if (me[2] - other[2]).abs() > 0.3 {
            return false;
        }
        self.player = me;
        [p.state.x, p.state.y, p.state.z] = me;
        p.face = wrap(self.yaw + if self.bout.facing(0) == 1 { 0. } else { PI });
        r.at = other;
        r.face = if self.bout.run.is_some_and(Clothesline::from_behind) {
            p.face
        } else {
            wrap(p.face + PI)
        };
        p.melee.paired_defense(&self.bout.players[0]);
        true
    }

    /// Only a confirmed landing transfers the resident to a personal
    /// fall clock. A missed grab, refused throw or reversed lead cannot
    /// put a standing walker on the pavement.
    pub fn release(&self, r: &mut Resident) {
        let b = &self.bout;
        let hit = b.feedback;
        if b.run.is_some() || hit.who != 0 {
            return;
        }
        let grounded = (hit.action.ends_grounded() || hit.action == Action::Mount)
            && hit.action != Action::Sprawl
            && matches!(
                hit.kind,
                ResultKind::Landed | ResultKind::Blocked | ResultKind::Held
            );
        if grounded {
            // The hip/shoulder receiver lands feet away from the thrower.
            // A body slam lands across the street axis. Start the solo
            // get-up in that same orientation instead of spinning on impact.
            let facing = match hit.action {
                Action::Slam => -FRAC_PI_2,
                Action::Bridge => 0.,
                _ => PI,
            };
            r.face = wrap(self.yaw + facing);
            r.knockdown = Some(Knockdown {
                age: released_knockdown(&b.players[1], r.hp == 0),
                forward: false,
            });
        } else if r.hp == 0 {
            // A standing KO still needs the drop, then stays down until
            // the room releases the resident. The attacker is free.
            r.knockdown = Some(Knockdown {
                age: 4,
                forward: false,
            });
        }
    }

    pub fn can_leave(&self) -> bool {
        !self.mobile && self.bout.street_can_move()
    }

    pub fn step(
        &mut self,
        r: &mut Resident,
        pit: &mut MobPit,
        ctx: &mut Ctx<'_, MobPit>,
        id: PlayerId,
        cars: &[Vehicle],
        reserved: &[crowd::Reserved],
    ) -> bool {
        if ctx.tick().saturating_sub(self.last_input) > 60 && r.hp != 0 {
            return false;
        }
        let mut keys = self.next(ctx.tick());
        let serial = self.bout.feedback.serial;
        let floor = Footing::new(&pit.movement, ctx.colliders(), cars);
        let p = pit.players.get_mut(&id).unwrap();
        if self.mobile {
            if p.swing_cd > 0 || p.shot_anim > 0 || p.hands.visible() != 0 {
                keys &= !ATTACK;
            }
            self.windup(&floor, p, r, keys);
        }
        let keys = if self.mobile || self.bout.run.is_some() {
            0
        } else {
            self.punches(keys)
        };
        let before = self.bout.exchange;
        self.playback.record(&mut self.bout, keys);
        let space = floor.avoiding(id, reserved);
        let fits = self.landing(&space);
        let held = !fits
            && space.connect(self.player, r.at, RADIUS)
            && self.bout.retain_street_grip(before);
        if (!fits && !held) || !self.place(&floor, p, r) {
            if !self.mobile && self.bout.exchange.is_none_or(|pair| pair.lead != 1) {
                ctx.send(id, &PitEvent::FightRefused { reason: FOOTING });
            }
            return false;
        }
        if held {
            // Viewers reconstruct from the accepted grip, never from
            // the throw input that we rejected at this intersection.
            self.playback = Playback::new(&self.bout);
            self.inputs.clear();
            self.held = 0;
            ctx.send(id, &PitEvent::FightRefused { reason: NO_LANDING });
        }
        let b = &self.bout;
        if let Some(pair) = b.exchange.filter(|pair| {
            pair.lead == 0
                && pair.action == Action::Whip
                && pair.age >= game_sim::mobpit::fight::WHIP_RELEASE
        }) {
            // Release the player's skeleton while the same pedestrian
            // continues on the actual heading that cleared the street.
            let yaw = wrap(self.yaw + if pair.whip_direction < 0 { PI } else { 0. });
            r.run = Some(Runout::new(yaw));
            return false;
        }
        if let Some(run) = b.run.filter(|_| b.players[0].age >= Clothesline::RELEASE) {
            // Continue at a jog if the movement stick was held. From
            // here the player can turn and the victim finishes alone.
            if self.pressed & (UP | DOWN | LEFT | RIGHT) != 0 {
                p.state.vx = 3.3 * self.yaw.cos();
                p.state.vy = 3.3 * self.yaw.sin();
            }
            r.knockdown = Some(Knockdown {
                age: (Clothesline::RELEASE - Clothesline::CONTACT) as u8,
                forward: run.from_behind(),
            });
            return false;
        }
        let hit = b.feedback;
        if serial != hit.serial && hit.points > 0 {
            if hit.who == 0 {
                r.hp = r.hp.saturating_sub(hit.points);
                if r.hp == 0 && b.run.is_none() {
                    self.playback.knockout = Some(b.tick);
                }
            } else {
                let sector = game_sim::vesper::condition::Body::sector(
                    p.face,
                    [r.at[0] - p.state.x, r.at[1] - p.state.y],
                );
                let damage = p
                    .wardrobe
                    .kit()
                    .received(i32::from(hit.points), hit.kind == ResultKind::Blocked);
                pit.hurt_player(ctx, id, damage, sector);
                if pit.players[&id].dead_until.is_some() {
                    r.release();
                    return false;
                }
            }
        }
        // A held direction can take the very first legal step. Do not
        // wait for a trip to the client and back to discover the release.
        // Idle players still get the full slam/reap mount prompt.
        if self.can_leave() {
            let driving = ctx.tick().saturating_sub(self.last_input) < 4
                && self.pressed & (LEFT | RIGHT | UP | DOWN) != 0
                && self.pressed & (ATTACK | GUARD) == 0;
            if driving || r.hp == 0 || matches!(b.players[0].action, Action::Ready | Action::Rise) {
                return false;
            }
        }
        b.exchange.is_some()
            || b.hit_stop != 0
            || b.players.iter().any(|p| p.action != Action::Ready)
            || b.tick < 6 && keys & GUARD != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Collider;
    use game_sim::mobpit::sparring::WRESTLE;

    fn slam() -> (RoomMovement, Motion) {
        let room = RoomMovement::new(PitRoomContext {
            seed: rooms::DEFAULT_SEED,
            x: 20,
            y: -60,
        });
        let mut bout = Bout::street(940, None, Default::default(), None);
        for tick in 0..50 {
            let keys = match tick {
                0 => GRAB,
                30 => UP | HEAVY,
                _ => 0,
            };
            bout.step([keys | WRESTLE, 0]);
            if bout.players[0].action == Action::Slam {
                break;
            }
        }
        assert_eq!(bout.players[0].action, Action::Slam);
        (room, Motion::new(1, 1, [-0.47, 0., 0.], 0., bout, 0))
    }

    #[test]
    fn two_players_cannot_commit_to_the_same_landing() {
        let (room, mut motion) = slam();
        let solids = room.colliders();
        let floor = Footing::new(&room, &solids, &[]);
        let mut other = Vec::new();
        motion.reserve(PlayerId(1), &mut other);
        assert!(motion.landing(&floor.avoiding(PlayerId(1), &other)));
        assert!(!motion.landing(&floor.avoiding(PlayerId(2), &other)));
        // Even with the roots out of the way, the limbs need room.
        assert!(other[1..]
            .iter()
            .any(|s| s.overlaps(PlayerId(2), [0., -1.18, 0.], 0.1)));
        assert!(!other[0].overlaps(PlayerId(2), [0., -1.18, 0.], 0.1));
    }

    #[test]
    fn a_lamppost_clear_of_both_roots_still_changes_a_slam() {
        let (room, mut motion) = slam();
        let mut solids = room.colliders();
        assert!(motion.landing(&Footing::new(&room, &solids, &[])));
        assert_eq!(motion.turn, 0.);
        solids
            .push(Collider::aabb([-0.05, -1.3], [0.05, -1.18], 3.).on_layers(rooms::LAYER_FIXTURE));
        let floor = Footing::new(&room, &solids, &[]);
        assert!(floor.throw_clear([-0.6, 0., 0.], [0.81, 0., 0.], 0.38));
        assert!(motion.landing(&floor));
        assert!(motion.turn.abs() > 0.5);
    }
}
