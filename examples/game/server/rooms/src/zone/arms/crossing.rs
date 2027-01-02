//! Continue a round in a running adjacent room. Preserve the rest of the
//! current chord so neither gravity nor penetration is applied twice at a
//! seam. Kill credit travels on the verified zone envelope, never in input.
use super::*;
use distributed_game::collide::{Exit, Trace};

#[derive(Debug, Clone, PartialEq, GameRecord)]
pub struct GunLeg {
    pub source: String,
    pub name: String,
    pub companion: u8,
    pub by: u32,
    pub shot: u16,
    pub round: u8,
    pub slot: u8,
    pub parts: u8,
    pub step: u8,
    pub age: u16,
    pub hops: u8,
    pub bounces: u8,
    pub passed: u8,
    pub penetration: f32,
    pub distance: f32,
    pub remainder: f32,
    pub speed: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub dx: f32,
    pub dy: f32,
    pub dz: f32,
}

// At most two sides for every room's width of travel, plus the corners
// reached by a reflected beam. Each zone forwards at most one leg per pellet.
const MAX_HOPS: u8 = 18;

pub(super) fn leaving(from: Point, end: Point) -> Option<Exit> {
    if end[0].abs().max(end[1].abs()) <= movement::HALF {
        return None;
    }
    Trace {
        hits: Vec::new(),
        end,
    }
    .exit_box(from, movement::HALF)
}

impl Killer {
    /// Say something to another room for them.
    pub(in crate::zone) fn send(&self, ctx: &mut Ctx<'_, MobPit>, to: &str, message: &PitMessage) {
        match self {
            Killer::Here(player) => ctx.send_zone_for(*player, to, message),
            Killer::Next { principal, .. } => ctx.send_zone_as(principal, to, message),
            Killer::Nobody => {}
        }
    }
}

impl Ordnance {
    /// Who fired walks on to the next room. What is in the air stays theirs.
    pub(in crate::zone) fn leave(&mut self, player: PlayerId, now: &Killer) {
        for v in &mut self.volleys {
            if matches!(v.killer, Killer::Here(id) if id == player) {
                v.killer = now.clone();
            }
        }
    }
}

impl MobPit {
    /// For another room to know them by: the room they are in, their name and
    /// that of their animal.
    pub(in crate::zone) fn credit(&self, ctx: &Ctx<'_, Self>, by: &Killer) -> (String, String, u8) {
        match by {
            Killer::Here(player) => {
                let p = self.players.get(player);
                let (name, companion) = p
                    .map(|p| (p.name.clone(), p.companion_credit()))
                    .unwrap_or_default();
                (ctx.zone_id().to_owned(), name, companion)
            }
            Killer::Next {
                source,
                name,
                companion,
                ..
            } => (source.clone(), name.clone(), *companion),
            Killer::Nobody => Default::default(),
        }
    }

    pub(super) fn forward_round(
        &self,
        ctx: &mut Ctx<'_, Self>,
        v: &Volley,
        r: &Round,
        exit: &Exit,
        left: f32,
        bounces: u8,
    ) {
        if v.hops >= MAX_HOPS || r.distance + exit.travelled >= v.gun.range - GAP {
            return;
        }
        let [sx, sy] = exit.side;
        let (rx, ry) = self.room.room;
        if rooms::arms::yard::practice((rx + sx, ry + sy)) {
            return;
        }
        let to = room_zone((rx + sx, ry + sy));
        let [x, y, z] = delta(
            exit.point,
            [
                sx as f32 * rooms::ROOM_SIZE,
                sy as f32 * rooms::ROOM_SIZE,
                0.,
            ],
        );
        let [dx, dy, dz] = exit.dir;
        let age = ctx
            .rewind()
            .latest()
            .map_or(Duration::ZERO, |f| f.time().saturating_sub(v.time));
        let (_, name, companion) = self.credit(ctx, &v.killer);
        let leg = PitMessage::GunLeg(GunLeg {
            source: if v.source.is_empty() {
                ctx.zone_id().to_string()
            } else {
                v.source.clone()
            },
            name,
            companion,
            by: v.by,
            shot: v.shot,
            round: r.number,
            slot: v.gun.slot,
            parts: v.parts,
            step: v.step.max(1),
            age: age.as_millis().min(u128::from(u16::MAX)) as u16,
            hops: v.hops + 1,
            bounces,
            passed: r.pierce.passed,
            penetration: r.pierce.left,
            distance: r.distance + exit.travelled,
            remainder: (left - exit.travelled).max(0.),
            speed: length(r.flight.velocity),
            x,
            y,
            z,
            dx,
            dy,
            dz,
        });
        v.killer.send(ctx, &to, &leg);
    }

    pub(in crate::zone) fn receive_round(
        &mut self,
        ctx: &mut Ctx<'_, Self>,
        from: &ZoneSender,
        leg: GunLeg,
    ) {
        let Some(principal) = from.principal.clone() else {
            return;
        };
        let Some((fx, fy)) = parse_room(&from.zone) else {
            return;
        };
        let (rx, ry) = self.room.room;
        let Some(gun) = leg.checked((rx - fx, ry - fy)) else {
            return;
        };
        let time = {
            let rewind = ctx.rewind();
            let Some(frame) = rewind.latest() else {
                return;
            };
            let past = frame
                .time()
                .saturating_sub(Duration::from_millis(leg.age.into()));
            past.max(rewind.oldest().map_or(past, |f| f.time()))
        };
        let dir = [leg.dx, leg.dy, leg.dz];
        let start = along([leg.x, leg.y, leg.z], dir, GAP);
        let remainder = (leg.remainder - GAP).max(0.);
        let end = along(start, dir, remainder);
        let mut pierce = Pierce::new(gun.penetration);
        pierce.left = leg.penetration;
        pierce.passed = leg.passed;
        self.ordnance.volleys.push(Volley {
            killer: Killer::Next {
                principal,
                source: leg.source.clone(),
                name: leg.name,
                companion: leg.companion,
            },
            source: leg.source,
            hops: leg.hops,
            by: leg.by,
            shot: leg.shot,
            gun,
            parts: leg.parts,
            step: leg.step,
            time,
            bout: None,
            origin: start,
            dir,
            rounds: vec![Round {
                number: leg.round,
                flight: Flight::launch(end, dir, leg.speed),
                remainder: Some(remainder),
                bounces: leg.bounces,
                distance: leg.distance + GAP,
                pierce,
                passed: [0; 2],
            }],
        });
    }
}

impl GunLeg {
    fn checked(&self, step: (i32, i32)) -> Option<Ballistics> {
        let gun = Ballistics::with(self.slot, self.parts)?;
        let (across, along, inward) = match step {
            (s @ (-1 | 1), 0) => (self.x * s as f32, self.y, self.dx * s as f32),
            (0, s @ (-1 | 1)) => (self.y * s as f32, self.x, self.dy * s as f32),
            _ => return None,
        };
        // What gravity can have given or taken since it was fired.
        let fall = GRAVITY * STEP * f32::from(self.step) + 0.1;
        let speed = if self.slot == LASER { 0. } else { gun.speed };
        let max = if self.slot == LASER {
            gun.range
        } else {
            (gun.speed + fall) * STEP
        };
        ([
            self.x,
            self.y,
            self.z,
            self.dx,
            self.dy,
            self.dz,
            self.remainder,
            self.distance,
            self.speed,
            self.penetration,
        ]
        .iter()
        .all(|v| v.is_finite())
            && parse_room(&self.source).is_some()
            && self.round < gun.pellets
            && self.step < TICKS
            && (1..=MAX_HOPS).contains(&self.hops)
            && self.passed <= rooms::arms::ballistics::PASSES
            && self.bounces <= gun.bounces
            && (self.speed - speed).abs() <= fall
            && (0.0..=gun.penetration).contains(&self.penetration)
            && (0.0..gun.range).contains(&self.distance)
            && (0.0..=max + 0.01).contains(&self.remainder)
            && self.remainder + self.distance <= gun.range + 0.02
            && (across + movement::HALF).abs() < 0.01
            && along.abs() <= movement::HALF + 0.01
            && inward > 0.
            && (length([self.dx, self.dy, self.dz]) - 1.).abs() < 0.001)
            .then_some(gun)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_only_at_an_open_edge_never_a_hit_on_the_side() {
        for (axis, sign) in [(0, 1.), (0, -1.), (1, 1.), (1, -1.)] {
            let mut end = [1., 1., 1.5];
            let from = end;
            end[axis] = sign * movement::HALF;
            assert!(leaving(from, end).is_none());
            end[axis] += sign;
            let exit = leaving(from, end).unwrap();
            assert_eq!(exit.side[axis], sign as i32);
            assert!((exit.point[axis] - sign * movement::HALF).abs() < 1e-4);
            assert!((exit.travelled + 1. - length(delta(end, from))).abs() < 1e-4);
        }
    }

    #[test]
    fn a_visiting_round_has_bounded_remaining_flight_and_no_extra_damage() {
        let gun = Ballistics::of(4).unwrap();
        let leg = GunLeg {
            companion: 3,
            source: "pit.0.0".into(),
            name: "Test".into(),
            by: 1001,
            shot: 9,
            round: 0,
            slot: 4,
            parts: 0,
            step: 1,
            age: 60,
            hops: 1,
            bounces: 0,
            passed: 0,
            penetration: gun.penetration,
            distance: 15.,
            remainder: 11.,
            speed: gun.speed,
            x: -movement::HALF,
            y: 0.,
            z: 1.45,
            dx: 1.,
            dy: 0.,
            dz: 0.,
        };
        let checked = leg.checked((1, 0)).unwrap();
        assert_eq!(checked.damage, gun.damage);
        for step in [(0, 1), (0, 0), (-1, 0), (2, 0)] {
            assert!(leg.checked(step).is_none());
        }
        for bad in [
            GunLeg {
                step: TICKS,
                ..leg.clone()
            },
            GunLeg {
                speed: f32::NAN,
                ..leg.clone()
            },
            GunLeg {
                dx: -1.,
                ..leg.clone()
            },
            GunLeg {
                remainder: 50.,
                ..leg.clone()
            },
            GunLeg {
                penetration: gun.penetration + 1.,
                ..leg.clone()
            },
            GunLeg {
                bounces: 1,
                ..leg.clone()
            },
            GunLeg {
                distance: gun.range,
                ..leg.clone()
            },
        ] {
            assert!(bad.checked((1, 0)).is_none());
        }
    }
}
