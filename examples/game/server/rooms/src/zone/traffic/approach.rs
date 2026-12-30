//! A cab on a service lane can be less than two metres from a room
//! boundary. Let it see the road into the next block before it turns.
//! These short-lived hints can only affect yielding. They never take
//! ownership of a car, install a collider, wake a room or move a player.
use super::*;

type Room = (i32, i32);
const LIFE_MS: u64 = 600;
const LOOK_SECONDS: f32 = 2.8;

/// A vehicle approaching the shared boundary, in the sending room's frame.
#[derive(Debug, Clone, Copy, PartialEq, GameRecord)]
pub struct ApproachingVehicle {
    sent: u64,
    drive: u32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

impl ApproachingVehicle {
    /// The first edge the velocity ray reaches. A sliding car can leave
    /// a block sideways and a reversing one can leave tail first.
    fn exit(self, (x, y): Room) -> Option<Room> {
        if ![self.x, self.y, self.vx, self.vy]
            .into_iter()
            .all(f32::is_finite)
            || self.x.abs().max(self.y.abs()) > movement::HALF + 1.
            || self.vx.abs().max(self.vy.abs()) > 17.
            || Drive(self.drive).kind().is_none()
        {
            return None;
        }
        let time = |pos: f32, v: f32| {
            if v.abs() < 0.001 {
                f32::INFINITY
            } else {
                (movement::HALF.copysign(v) - pos) / v
            }
        };
        let tx = time(self.x, self.vx);
        let ty = time(self.y, self.vy);
        if tx.min(ty) > LOOK_SECONDS || self.vx.hypot(self.vy) <= 1.8 {
            return None;
        }
        if tx < ty {
            Some((x.checked_add(self.vx.signum() as i32)?, y))
        } else {
            Some((x, y.checked_add(self.vy.signum() as i32)?))
        }
    }

    fn in_room(mut self, from: Room, to: Room) -> Option<Self> {
        if self.exit(from)? != to {
            return None;
        }
        self.x += (from.0 - to.0) as f32 * rooms::ROOM_SIZE;
        self.y += (from.1 - to.1) as f32 * rooms::ROOM_SIZE;
        Some(self)
    }

    fn vehicle(self, now: u64) -> Option<Vehicle> {
        let dt = now.saturating_sub(self.sent) as f32 * 0.001;
        Vehicle::of(MoveState {
            x: self.x + dt * self.vx,
            y: self.y + dt * self.vy,
            drive: self.drive,
            ..Default::default()
        })
    }
}

impl Street {
    fn notice(&mut self, from: Room, to: Room, now: u64, warning: ApproachingVehicle) {
        if now.abs_diff(warning.sent) > LIFE_MS {
            return;
        }
        let Some(warning) = warning.in_room(from, to) else {
            return;
        };
        self.approaches
            .retain(|(_, a)| now.abs_diff(a.sent) <= LIFE_MS);
        let plate = Drive(warning.drive).id();
        if let Some((_, old)) = self
            .approaches
            .iter_mut()
            .find(|(zone, a)| *zone == from && Drive(a.drive).id() == plate)
        {
            if old.sent < warning.sent {
                *old = warning;
            }
        } else if self.approaches.len() < 32 {
            self.approaches.push((from, warning));
        }
    }

    pub(super) fn incoming(&mut self, now: u64, cab: Vehicle, motors: &mut Vec<Vehicle>) {
        self.approaches
            .retain(|(_, a)| now.abs_diff(a.sent) <= LIFE_MS);
        for &(_, hint) in &self.approaches {
            if let Some(v) = hint.vehicle(now) {
                v.approach([hint.vx, hint.vy], cab, motors);
            }
        }
    }
}

impl MobPit {
    pub(in crate::zone) fn receive_approach(
        &mut self,
        from: &ZoneSender,
        now: u64,
        hint: ApproachingVehicle,
    ) {
        if let Some(source) = parse_room(&from.zone) {
            self.street.notice(source, self.room.room, now, hint);
        }
    }

    pub(super) fn warn_traffic(&self, ctx: &mut Ctx<'_, Self>) {
        if !self.tick.is_multiple_of(6) {
            return;
        }
        for p in self.players.values() {
            let s = p.state;
            if s.drive == 0
                || p.leaving
                || p.dead_until.is_some()
                || s.z.abs() > 1.5
                || Vehicle::of(s).is_none()
            {
                continue;
            }
            let hint = ApproachingVehicle {
                sent: ctx.unix_ms(),
                drive: s.drive,
                x: s.x,
                y: s.y,
                vx: s.vx,
                vy: s.vy,
            };
            let Some(to) = hint.exit(self.room.room) else {
                continue;
            };
            if city::block(self.room.seed, to).is_some() {
                ctx.send_zone(&room_zone(to), &PitMessage::Approach(hint));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_block_sees_approaching_traffic_only_while_it_is_fresh() {
        let mut street = Street::new(
            &PitRoomContext {
                seed: 1,
                x: 20,
                y: -59,
            },
            false,
        );
        let from = (20, -60);
        let to = (20, -59);
        let car = ApproachingVehicle {
            sent: 800,
            drive: Drive::new(121, 0., 0.).0,
            x: 2.06,
            y: 10.,
            vx: 0.,
            vy: 12.,
        };
        for bad in [
            ApproachingVehicle {
                vx: f32::NAN,
                ..car
            },
            ApproachingVehicle { vy: -12., ..car },
            ApproachingVehicle { vy: 1., ..car },
            ApproachingVehicle { sent: 0, ..car },
        ] {
            street.notice(from, to, 900, bad);
        }
        street.notice((19, -60), to, 900, car);
        assert!(street.approaches.is_empty());
        let update = ApproachingVehicle {
            sent: 1000,
            y: 12.4,
            ..car
        };
        street.notice(from, to, 1000, update);
        street.notice(from, to, 1010, car);
        assert_eq!(street.approaches.len(), 1);
        let v = street.approaches[0].1.vehicle(1100).unwrap();
        assert!((v.y + 26.4).abs() < 0.001);
        let mut lanes = Vec::new();
        street.incoming(1100, v, &mut lanes);
        assert!(!lanes.is_empty());
        lanes.clear();
        street.incoming(1601, v, &mut lanes);
        assert!(lanes.is_empty());
        assert!(street.approaches.is_empty());
    }
}
