//! How a mob gets past what stands in its way.
use super::*;
use std::f32::consts::FRAC_PI_6;

/// How far its way has to be free before it goes straight on again (m).
const SEES: f32 = 0.8;

impl Mob {
    /// Its step from where it stood to where it is now, as far as the room lets it.
    /// What it does not slip along it walks around: to one side, until its way is
    /// free. Some go left and some right.
    pub(super) fn tread(&mut self, room: &RoomMovement, from: [f32; 2], radius: f32) {
        let goal = match self.state {
            MobState::Chase => f32::INFINITY,
            MobState::Return => dist(self.home, from.into()),
            _ => 0.,
        };
        let way = [self.x - from[0], self.y - from[1]];
        let far = way[0].hypot(way[1]);
        let to = |turn: f32, k: f32| {
            let (sin, cos) = turn.sin_cos();
            let [x, y] = way;
            [
                from[0] + k * (cos * x - sin * y),
                from[1] + k * (sin * x + cos * y),
            ]
        };
        let tread = |p| room.tread_at(from, p, radius, self.support.z, mob_height(self.tier));
        let free = |p: &[f32; 2]| tread(*p) == *p;
        let straight = if self.round == 0. || goal == 0. {
            let next = tread(to(0., 1.));
            (goal == 0. || dist(next.into(), from.into()) >= 0.5 * far).then_some(next)
        } else {
            free(&to(0., (SEES.min(goal) / far).max(1.))).then(|| to(0., 1.))
        };
        if straight.is_some() {
            self.round = 0.;
        } else if self.round == 0. {
            self.round = if self.id.get().is_multiple_of(2) {
                1.
            } else {
                -1.
            };
        }
        let around = || {
            let mut turns = (1..=8).map(|i| to(self.round * f32::from(i as u8) * FRAC_PI_6, 1.));
            turns.find(free)
        };
        let next = straight.or_else(around).unwrap_or_else(|| {
            // Into a corner. The other way, then.
            self.round = -self.round;
            from
        });
        [self.x, self.y] = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::{HostConfig, ManualClock, Role, TicketClaims, ZoneHost};
    use std::sync::Arc;

    /// How long a mob at one place needs to get at a player who stands still at
    /// another one, in ticks.
    fn hunt(zone: &str, id: u32, from: [f32; 2], to: [f32; 2]) -> Option<usize> {
        let clock = ManualClock::new();
        let config = RoomConfig::for_zone(zone, game_sim::mobpit::DEFAULT_SEED).unwrap();
        let host = HostConfig::default();
        let mut room = ZoneHost::<MobPit>::new(zone, host, Arc::new(clock.clone()), config);
        let claims = TicketClaims::new("bait", zone, u64::MAX, "hunt", Role::Player);
        room.join(&claims, 0, "").unwrap();
        let pit = room.zone_mut();
        for mob in &mut pit.mobs {
            (mob.state, mob.respawn_at) = (MobState::Dead, u64::MAX);
        }
        let (&player, p) = pit.players.iter_mut().next().unwrap();
        [p.state.x, p.state.y] = to;
        pit.place_mob(id, from[0], from[1]);
        let mob = &mut pit.mobs[id as usize - 1];
        (mob.tier, mob.hp) = (1, 100);
        (mob.state, mob.target) = (MobState::Chase, Some(player));
        (0..30 * 30).find(|_| {
            clock.advance(Duration::from_micros(33_334));
            room.advance();
            room.drain_outbound();
            room.zone().mobs[id as usize - 1].state == MobState::Windup
        })
    }

    #[test]
    fn a_mob_walks_around_a_building() {
        // Straight across a market stall, and across a house with its yard.
        for (zone, from, to) in [
            ("pit.1.3", [-10.5, -2.], [-7.5, -2.]),
            ("pit.1.2", [10., -17.], [10., -1.5]),
        ] {
            for id in [1, 2] {
                let ticks = hunt(zone, id, from, to);
                println!("{zone}, mob {id}: {ticks:?} ticks");
                assert!(ticks.is_some(), "mob {id} is stuck in {zone}");
            }
        }
    }
}
