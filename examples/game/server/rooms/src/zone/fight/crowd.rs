//! Give a street fight room without removing the surrounding population.
//! Someone whose route takes them across a grip or landing steps clear,
//! watches briefly, then walks back to the same point on the same route.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Span(pub [f32; 3], pub [f32; 3]);

impl Span {
    fn nearest(self, p: [f32; 3]) -> [f32; 3] {
        let [x, y, z] = self.0;
        let dx = self.1[0] - x;
        let dy = self.1[1] - y;
        let t =
            (((p[0] - x) * dx + (p[1] - y) * dy) / (dx * dx + dy * dy).max(0.0001)).clamp(0., 1.);
        [x + t * dx, y + t * dy, z]
    }
}

/// Other players are not movable pedestrians. Give a committed
/// exchange its swept volume until the players have their feet back.
pub(super) struct Reserved {
    pub owner: PlayerId,
    pub path: Span,
    pub radius: f32,
}

impl Reserved {
    pub fn overlaps(&self, id: PlayerId, at: [f32; 3], radius: f32) -> bool {
        self.owner != id
            && (self.path.0[2] - at[2]).abs() < 1.75
            && distance(at, self.path.nearest(at)) < self.radius + radius
    }
}

const CLEARANCE: f32 = 1.75;

impl Fights {
    /// A road can be open at join time and under the nose of a cab one
    /// tick later. Start a fresh visitor on a pavement, cycling the four
    /// corners before trying places further along the same sidewalks.
    pub(in crate::zone) fn arrival(
        &self,
        pit: &MobPit,
        id: PlayerId,
        solids: &Colliders,
    ) -> MoveState {
        let ground = pit.movement.ground();
        let fallback = || spawn_state(id, ground, pit.room.room);
        if pit.movement.layout().city.is_empty() {
            return fallback();
        }
        let cars: Vec<_> = pit
            .players
            .values()
            .filter_map(|p| Vehicle::of(p.state))
            .collect();
        let reserved = self.occupied(pit);
        let floor = Footing::new(&pit.movement, solids, &cars);
        let space = floor.avoiding(id, &reserved);
        for (u, v) in [(4.5, 4.5), (4.3, 8.4), (8.4, 4.3)] {
            let corners = [(-u, -v), (u, -v), (u, v), (-u, v)];
            for i in 0..corners.len() {
                let (x, y) = corners[(id.0 as usize + i) % corners.len()];
                if let Some([x, y, z]) = space.stand([x, y, 0.], 0.58) {
                    return rooms::canonicalize(MoveState {
                        x,
                        y,
                        z,
                        ..MoveState::default()
                    });
                }
            }
        }
        fallback()
    }

    pub(super) fn reserved(&self, pit: &MobPit) -> Vec<Reserved> {
        if pit.players.len() < 2 {
            return Vec::new();
        }
        self.occupied(pit)
    }

    fn occupied(&self, pit: &MobPit) -> Vec<Reserved> {
        let mut reserved = Vec::new();
        for (&id, p) in &pit.players {
            if !p.leaving && p.dead_until.is_none() && p.state.drive == 0 {
                let at = position(p);
                reserved.push(Reserved {
                    owner: id,
                    path: Span(at, at),
                    radius: RADIUS,
                });
            }
        }
        for r in self.people.values() {
            if let (Some(owner), Some(m)) = (r.target, &r.motion) {
                m.reserve(owner, &mut reserved);
            }
        }
        reserved
    }

    /// On a collision course a walker waits at arm's length. Make that
    /// pause visible to observers too. Their slot stays available to grab.
    pub(super) fn yield_to_players(&mut self, pit: &MobPit) {
        for (i, &(w, fallen)) in self.routes.iter().enumerate() {
            if fallen || self.people.contains_key(&i) {
                continue;
            }
            let at = [w.x, w.y, 0.];
            if pedestrian_in_path(pit, at, 0.79).is_some() || passing(pit, at).is_some() {
                self.people.insert(i, Resident::new(w));
            }
        }
    }

    pub(super) fn make_room(&mut self, pit: &MobPit) -> Vec<Span> {
        let mut space = Vec::new();
        for r in self.people.values() {
            if r.knockdown.is_some() {
                space.push(Span(r.at, r.at));
                continue;
            }
            let Some(id) = r.target else { continue };
            let Some(p) = pit.players.get(&id) else {
                continue;
            };
            let at = position(p);
            if let Some(run) = &r.run {
                space.push(Span(r.at, run.ahead(r.at)));
                continue;
            }
            // Don't displace the entire street in a long chase.
            if distance(at, r.at) <= 3.2 {
                space.push(Span(at, r.at));
                if let Some(m) = &r.motion {
                    let [a, b] = m.span();
                    space.push(Span(a, b));
                }
            }
        }
        if !space.is_empty() {
            for (i, &(w, fallen)) in self.routes.iter().enumerate() {
                let at = [w.x, w.y, 0.];
                if !fallen
                    && space
                        .iter()
                        .any(|s| distance(at, s.nearest(at)) < CLEARANCE)
                {
                    self.people.entry(i).or_insert_with(|| Resident::new(w));
                }
            }
        }
        space
    }
}

fn pedestrian_in_path(pit: &MobPit, at: [f32; 3], radius: f32) -> Option<[f32; 3]> {
    pit.players
        .values()
        .filter(|p| available(p))
        .map(position)
        .filter(|p| (p[2] - at[2]).abs() < 0.32 && distance(at, *p) < radius)
        .min_by(|a, b| distance(at, *a).total_cmp(&distance(at, *b)))
}

// Let a person who is about to be walked into make one deliberate
// sidestep. Waiting directly in front of the player is a two-way lock:
// the player's close-range braking also waits for the person to move.
fn passing(pit: &MobPit, at: [f32; 3]) -> Option<([f32; 2], f32)> {
    pit.players.values().filter(|p| available(p)).find_map(|p| {
        let s = p.state;
        let speed = s.vx.hypot(s.vy);
        if speed < 1.05 || (s.z - at[2]).abs() > 0.32 {
            return None;
        }
        let (u, v) = (s.vx / speed, s.vy / speed);
        let (dx, dy) = (at[0] - s.x, at[1] - s.y);
        let along = dx * u + dy * v;
        let lateral = dy * u - dx * v;
        (along > 0. && along < (speed * 0.37).clamp(0.95, 1.65) && lateral.abs() < 0.64)
            .then_some(([-v, u], lateral))
    })
}

impl Resident {
    pub(super) fn wait_for_space(&mut self, pit: &MobPit, floor: &Footing<'_>, home: Walk) -> bool {
        if self.aside.is_none() {
            if let Some(([nx, ny], offset)) = passing(pit, self.at) {
                let closest = 0.86_f32.copysign(offset);
                self.aside = [closest, -closest].into_iter().find_map(|side| {
                    let goal = [
                        self.at[0] + nx * (side - offset),
                        self.at[1] + ny * (side - offset),
                    ];
                    floor.sweep(self.at, goal, RADIUS).map(|_| goal)
                });
            }
        }
        if let Some(goal) = self.aside {
            let prev = self.at;
            self.walk(floor, goal, 2.85);
            if distance(prev, self.at) > 0.001 {
                // A sidestep is lateral. Preserve the route heading so
                // a runner passing from behind still hits the back.
                self.face = home.yaw;
                return true;
            }
            self.aside = None;
        }
        let near = pedestrian_in_path(pit, self.at, 0.81).or_else(|| {
            let route = [home.x, home.y, 0.];
            (distance(self.at, route) < 0.55)
                .then(|| pedestrian_in_path(pit, route, 0.84))
                .flatten()
        });
        let Some(other) = near else { return false };
        let [x, y, _] = self.at;
        let yaw = (other[1] - y).atan2(other[0] - x);
        self.face = yaw;
        if distance(self.at, other) < 0.64 {
            self.walk(
                floor,
                [other[0] - yaw.cos() * 0.72, other[1] - yaw.sin() * 0.72],
                1.65,
            );
        } else {
            self.velocity = [0.; 2];
        }
        true
    }

    pub(super) fn stand_clear(
        &mut self,
        floor: &Footing<'_>,
        home: Walk,
        space: &[Span],
        tick: u64,
    ) -> bool {
        let at = self.at;
        let route = [home.x, home.y, 0.];
        let nearest = space
            .iter()
            .map(|s| s.nearest(at))
            .min_by(|&a, &b| distance(a, at).total_cmp(&distance(b, at)));
        let Some(other) = nearest else { return false };
        let gap = distance(at, other);
        let blocked = space
            .iter()
            .any(|s| distance(route, s.nearest(route)) < CLEARANCE);
        if gap >= CLEARANCE && !blocked && tick >= self.next {
            return false;
        }
        self.aside = None;
        let view = (other[1] - at[1]).atan2(other[0] - at[0]);
        if gap < CLEARANCE {
            self.next = tick + 21;
        }
        if gap < CLEARANCE + 0.36 {
            let goal = [other[0] - 2.15 * view.cos(), other[1] - 2.15 * view.sin()];
            self.walk(floor, goal, 2.9);
            self.face = if self.velocity[0].hypot(self.velocity[1]) > 0.2 {
                self.velocity[1].atan2(self.velocity[0])
            } else {
                view
            };
        } else {
            self.face = view;
            self.velocity = [0.; 2];
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_near_a_landing_take_continuous_steps_and_wait_off_the_path() {
        let room = RoomMovement::new(PitRoomContext {
            seed: rooms::DEFAULT_SEED,
            x: 20,
            y: -60,
        });
        let solids = room.colliders();
        let floor = Footing::new(&room, &solids, &[]);
        let path = Span([-1.4, 0., 0.], [1.4, 0., 0.]);
        let home = Walk {
            x: 0.,
            y: 0.92,
            vx: 0.,
            vy: -1.2,
            yaw: -1.571,
        };
        let mut person = Resident::new(home);
        for tick in 1..50 {
            let prev = person.at;
            assert!(person.stand_clear(&floor, home, &[path], tick));
            assert!(distance(prev, person.at) <= 0.10);
            assert!(person.at[1] >= prev[1]);
        }
        assert!(person.at[1] >= CLEARANCE);
        assert_eq!(person.velocity, [0., 0.]);
        assert!(person.target.is_none());
        assert!(!person.stand_clear(&floor, home, &[], 51));
    }
}
