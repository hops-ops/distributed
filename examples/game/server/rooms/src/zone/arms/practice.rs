//! Room-owned practice silhouettes and consenting fighters. Only a training
//! room allocates either. The same shot sweep, cover and damage falloff as
//! the open world decide which contact comes first.
use super::*;
use rooms::arms::{range, regions, yard};
use std::collections::VecDeque;

const SILHOUETTE: u32 = 1 << 30;
const HISTORY: usize = 18;

struct Lane {
    health: [u8; range::TARGETS],
    rise: [u64; range::TARGETS],
    dirty: bool,
}

impl Lane {
    fn new() -> Self {
        Self {
            health: std::array::from_fn(|i| range::target(i).health),
            rise: [0; range::TARGETS],
            dirty: true,
        }
    }
    fn score(&mut self, i: usize, damage: u8, tick: u64) -> bool {
        self.health[i] = self.health[i].saturating_sub(damage);
        if self.health[i] != 0 {
            return false;
        }
        self.rise[i] = tick + (range::RISE_MS * 30).div_ceil(1000);
        self.dirty = true;
        true
    }
    fn advance(&mut self, tick: u64) {
        for i in 0..range::TARGETS {
            if self.health[i] == 0 && tick >= self.rise[i] {
                self.health[i] = range::target(i).health;
                self.dirty = true;
            }
        }
    }
    fn state(&self, tick: u64) -> PitEvent {
        let mut fallen = 0;
        for (i, &health) in self.health.iter().enumerate() {
            if health == 0 {
                fallen |= 1 << i;
            }
        }
        PitEvent::RangeState {
            tick: tick as u32,
            fallen,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Body {
    pub player: PlayerId,
    pub entity: u32,
    pub feet: Point,
    pub pose: regions::Pose,
}

impl Body {
    pub fn of(id: PlayerId, p: &Player) -> Self {
        let arms = p.hands.visible();
        let stance = if arms >> 31 != 0 {
            rooms::arms::SLIDE
        } else {
            ((arms >> 13) & 3) as u8
        };
        let lean = if arms == 0 {
            0.
        } else {
            (((arms >> 15) & 7) as f32 - 3.) / 3.
        };
        Self {
            player: id,
            entity: p.id.0,
            feet: [p.state.x, p.state.y, p.state.z],
            pose: regions::Pose::of(stance, p.face).leaning(lean),
        }
    }
}

#[derive(Default)]
pub(in crate::zone) struct Practice {
    pub(in crate::zone) duel: Option<Box<duel::Ground>>,
    lane: Option<Box<Lane>>,
    history: VecDeque<(u64, Vec<Body>)>,
}

pub(super) struct Contact {
    pub id: u32,
    pub fighter: Option<PlayerId>,
    pub strike: regions::Strike,
}

impl Practice {
    pub fn for_room(room: (i32, i32)) -> Self {
        Self {
            duel: (room == yard::ROOM).then(Box::default),
            lane: (room == yard::RANGE).then(|| Box::new(Lane::new())),
            ..Self::default()
        }
    }
    pub fn greet(&self, ctx: &mut Ctx<'_, MobPit>, id: PlayerId) {
        if let Some(lane) = &self.lane {
            ctx.send(id, &lane.state(ctx.tick()));
        }
    }
    pub fn record(&mut self, ctx: &mut Ctx<'_, MobPit>, players: &BTreeMap<PlayerId, Player>) {
        if let Some(lane) = &mut self.lane {
            lane.advance(ctx.tick());
            if std::mem::take(&mut lane.dirty) || ctx.tick().is_multiple_of(6) {
                ctx.broadcast(&lane.state(ctx.tick()));
            }
        }
        if let Some(g) = &self.duel {
            let mut frame = if self.history.len() >= HISTORY {
                self.history.pop_front().unwrap().1
            } else {
                Vec::new()
            };
            frame.clear();
            for (&id, p) in players {
                if g.round_of(id).is_some() && !g.holding(id) {
                    frame.push(Body::of(id, p));
                }
            }
            self.history.push_back((ctx.tick(), frame));
        }
    }

    /// 10..15 in an idle gear word mean leave, join, practise, teams,
    /// free-for-all and edit. A shot never doubles as a vote.
    pub fn request(&mut self, id: PlayerId, p: &mut Player, input: PitInput) {
        let Some(cmd) = input.firearm().filter(|_| !input.fire()) else {
            return;
        };
        let action = (cmd.word & 15) as u8;
        if !(10..=15).contains(&action) {
            return;
        }
        if let Some(g) = &mut self.duel {
            let near = yard::inside(p.state.x, p.state.y, 0.5);
            if near && matches!(action, 11 | 13..=15) {
                let Some(kit) = g.selection(id, cmd) else {
                    return;
                };
                p.match_kit = kit;
                if g.competing(id) {
                    p.hands.prepare(kit);
                }
            }
            if action != 15 {
                g.ask(id, action - 10, near);
            }
        } else if self.lane.is_some() && action == 12 {
            p.hands.refill();
        }
    }
    pub fn competing(&self, id: PlayerId) -> bool {
        self.duel.as_ref().is_some_and(|g| g.competing(id))
    }
    pub fn holding(&self, id: PlayerId) -> bool {
        self.duel.as_ref().is_some_and(|g| g.holding(id))
    }
    pub fn round(&self, id: PlayerId) -> Option<u64> {
        self.duel.as_ref()?.round_of(id)
    }

    /// Meridian's close strike, using Mob Pit's rewind clock and shared
    /// exposure test. A wall can stop it even inside the forward arc.
    pub fn bash(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        players: &BTreeMap<PlayerId, Player>,
        id: PlayerId,
        timing: ShotTiming,
        strike: Strike,
    ) {
        use rooms::arms::moves::{STRIKE_ARC, STRIKE_POINTS, STRIKE_REACH};
        let Some(g) = self.duel.as_deref_mut() else {
            return;
        };
        let Some(me) = players.get(&id) else { return };
        let rewind = ctx.rewind();
        let Some(latest) = rewind.latest() else {
            return;
        };
        let delay = rewind
            .resolve(timing)
            .map_or(0, |r| (r.age.as_secs_f32() * 30.).round() as u64);
        let tick = latest.tick().saturating_sub(delay);
        let Some((_, frame)) = self.history.iter().min_by_key(|(at, _)| at.abs_diff(tick)) else {
            return;
        };
        let [x, y, z] = strike.at;
        let chest = [x, y, z + Body::of(id, me).pose.height * 0.7];
        let mut reach = STRIKE_REACH + 0.25;
        let mut best = None;
        for b in frame {
            if !g.opposed(id, b.player) {
                continue;
            }
            let (dx, dy) = (b.feet[0] - x, b.feet[1] - y);
            if dx.hypot(dy) > 0.3 && (dy.atan2(dx) - strike.face).cos() < STRIKE_ARC.cos() {
                continue;
            }
            if let Some((d, part)) =
                grenades::exposure(chest, b.feet, &b.pose.shape(), reach, |a, b| {
                    !blocked(ctx.colliders(), a, b)
                })
            {
                best = Some((b, part));
                reach = d;
            }
        }
        let Some((b, part)) = best else { return };
        let (s, c) = strike.face.sin_cos();
        let mut hit = ArmsHit::impact(
            0,
            5,
            Stuff::Flesh,
            along(b.feet, [0., 0., 1.], b.pose.height * 0.65),
            [-c, -s, 0.],
        );
        hit.target = b.entity;
        hit.zone = part as u8;
        (hit.damage, hit.down) =
            g.wound(id, b.player, STRIKE_POINTS, ctx.unix_ms(), [c * 2., s * 2.]);
        ctx.broadcast(&PitEvent::Bash {
            by: me.id.0,
            x,
            y,
            z,
            hit,
        });
    }

    pub(super) fn contact(
        &self,
        shooter: PlayerId,
        ray: &Ray,
        mut reach: f32,
        passed: [u32; 2],
        tick: f64,
    ) -> Option<Contact> {
        let mut first = None;
        let mut test = |id, fighter, feet, pose: regions::Pose| {
            if passed.contains(&id) {
                return;
            }
            if let Some(strike) = pose.shape().meet(feet, ray.origin, ray.dir, reach) {
                reach = strike.t;
                first = Some(Contact {
                    id,
                    fighter,
                    strike,
                });
            }
        };
        if let Some(lane) = &self.lane {
            for (i, &hp) in lane.health.iter().enumerate() {
                if hp == 0 {
                    continue;
                }
                let t = range::target(i);
                test(SILHOUETTE + i as u32, None, t.feet(tick), t.pose());
            }
        }
        if let Some(g) = &self.duel {
            let (_, frame) = self
                .history
                .iter()
                .min_by_key(|(at, _)| at.abs_diff(tick.round() as u64))?;
            for b in frame {
                if g.opposed(shooter, b.player) || g.teammates(shooter, b.player) {
                    test(b.entity, Some(b.player), b.feet, b.pose);
                }
            }
        }
        first
    }

    pub(super) fn shoot(
        &mut self,
        ctx: &mut Ctx<'_, MobPit>,
        v: &Volley,
        r: &Round,
        contact: Contact,
        ray: &Ray,
    ) -> ArmsHit {
        let part = contact.strike.part();
        let zone = match part {
            regions::Part::Head => Part::Head,
            regions::Part::Torso => Part::Body,
            _ => Part::Limb,
        };
        let damage = (f32::from(v.gun.points(r.distance, zone)) * r.pierce.share())
            .round()
            .max(1.) as u8;
        let mut result = ArmsHit::impact(
            r.number,
            5,
            Stuff::Flesh,
            ray.at(contact.strike.t),
            ray.dir.map(|n| -n),
        );
        result.zone = part as u8;
        result.target = contact.id;
        if let (Some(target), Some(g), Killer::Here(shooter)) =
            (contact.fighter, &mut self.duel, &v.killer)
        {
            (result.damage, result.down) = g.wound(
                *shooter,
                target,
                damage,
                ctx.unix_ms(),
                [ray.dir[0] * 3., ray.dir[1] * 3.],
            );
        } else if let Some(lane) = &mut self.lane {
            let index = (contact.id - SILHOUETTE) as usize;
            result.kind = 4;
            result.material = Stuff::Metal as u8;
            result.damage = damage;
            result.down = lane.score(index, damage, ctx.tick());
            let time = if v.gun.speed > 0. {
                (1000. * r.distance / v.gun.speed).round() as u16
            } else {
                0
            };
            ctx.broadcast(&PitEvent::RangeHit {
                by: v.by,
                shot: v.shot,
                round: r.number,
                target: index as u8,
                zone: result.zone,
                damage,
                down: result.down,
                distance: (100. * r.distance).round() as u16,
                time,
            });
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_moving_silhouette_is_rewound_hidden_by_cover_and_rises_after_three_seconds() {
        let mut p = Practice::for_room(yard::RANGE);
        let feet = range::target(1).feet(37.5);
        let from = [range::STATION[0], range::STATION[1], yard::FLOOR + 1.5];
        let dir = delta(along(feet, [0., 0., 1.], 1.25), from);
        let ray = Ray::new(from, dir, 20.);
        let shot = |p: &Practice, tick, reach| p.contact(PlayerId(1), &ray, reach, [0; 2], tick);
        assert!(shot(&p, 37.5, 8.).is_none());
        assert!(shot(&p, 112.5, 20.).is_none());
        assert_eq!(shot(&p, 37.5, 20.).unwrap().id, SILHOUETTE + 1);
        let l = p.lane.as_mut().unwrap();
        assert!(!l.score(1, 60, 38));
        assert!(l.score(1, 50, 39));
        l.advance(128);
        assert!(shot(&p, 37.5, 20.).is_none());
        p.lane.as_mut().unwrap().advance(129);
        assert!(shot(&p, 37.5, 20.).is_some());
        assert!(shot(&Practice::for_room((0, 0)), 37.5, 20.).is_none());
    }
}
