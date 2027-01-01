//! Local space for fighting, pursuing or returning through ordinary streets.
//! Clearance uses the resident room's collision floor and the same vehicle
//! footprints as traffic, without reserving a permanent fighting strip.
use super::*;
use distributed_game::collide::walkable;
use std::f32::consts::FRAC_PI_6;

const OBSTACLES: u32 = rooms::LAYER_SOLID
    | rooms::LAYER_PIECE
    | rooms::LAYER_FIXTURE
    | rooms::LAYER_PARKED
    | rooms::LAYER_SOIL;
const SUPPORT: u32 = (GROUND_MASK | rooms::LAYER_PIECE | rooms::LAYER_SOIL) & !rooms::LAYER_HOLE;
const WALK_STEP: f32 = rooms::STEP_UP;
const THROW_STEP: f32 = 0.22;
const WALK_HEIGHT: f32 = 1.82;
const THROW_HEIGHT: f32 = 2.60;
const SAMPLE: f32 = 0.10;

pub(super) struct Footing<'a> {
    movement: &'a RoomMovement,
    solids: &'a Colliders,
    traffic: &'a [Vehicle],
    others: Option<(PlayerId, &'a [crowd::Reserved])>,
}

impl<'a> Footing<'a> {
    pub(super) fn new(
        movement: &'a RoomMovement,
        solids: &'a Colliders,
        traffic: &'a [Vehicle],
    ) -> Self {
        Self {
            movement,
            solids,
            traffic,
            others: None,
        }
    }

    pub(super) fn avoiding<'b>(
        &'b self,
        id: PlayerId,
        people: &'b [crowd::Reserved],
    ) -> Footing<'b> {
        Footing {
            movement: self.movement,
            solids: self.solids,
            traffic: self.traffic,
            others: Some((id, people)),
        }
    }

    // Pick the surface at the actor's current level. A gallery roof or
    // another storey above the head is never a candidate.
    fn floor(&self, at: [f32; 2], feet: f32, step: f32) -> Option<f32> {
        let ground = self
            .movement
            .ground()
            .ground_below(at, feet + step + 0.001, SUPPORT)?;
        (walkable(ground.normal) && (ground.height - feet).abs() <= step + 0.001)
            .then_some(ground.height)
    }

    // Circle clearance includes the actual support under its rim, not just
    // the centre. Walking can straddle a low kerb and a throw can cross a
    // shallow street transition, but neither can span a trench or drop.
    fn support(&self, at: [f32; 3], radius: f32, step: f32) -> Option<(f32, f32)> {
        let [x, y, feet] = at;
        if !at.into_iter().all(f32::is_finite)
            || !radius.is_finite()
            || radius <= 0.
            || x.abs().max(y.abs()) + radius > movement::HALF
        {
            return None;
        }
        let floor = self.floor([x, y], feet, step)?;
        let diagonal = radius * std::f32::consts::FRAC_1_SQRT_2;
        let mut rim = floor;
        for (dx, dy) in [
            (radius, 0.),
            (-radius, 0.),
            (0., radius),
            (0., -radius),
            (diagonal, diagonal),
            (diagonal, -diagonal),
            (-diagonal, diagonal),
            (-diagonal, -diagonal),
        ] {
            rim = rim.max(self.floor([x + dx, y + dy], floor, step)?);
        }
        Some((floor, rim))
    }

    fn clear(
        &self,
        at: [f32; 3],
        radius: f32,
        step: f32,
        height: f32,
        from: Option<[f32; 3]>,
    ) -> Option<[f32; 3]> {
        let [x, y, _] = at;
        let here = [x, y];
        let (floor, rim) = self.support(at, radius, step)?;
        // A low walkable ledge under a foot isn't a wall against the body.
        // Resolve the overhead clearance at that higher supporting rim.
        let span = [rim + 0.10, rim + height];
        let blocked = if let Some([a, b, _]) = from {
            self.solids.stops([a, b], here, radius, span, OBSTACLES)
        } else {
            self.solids.overlaps(here, radius, span, OBSTACLES)
        };
        if blocked
            || self.others.is_some_and(|(id, others)| {
                others.iter().any(|p| p.overlaps(id, [x, y, floor], radius))
            })
        {
            return None;
        }

        for &vehicle in self.traffic {
            let chassis = vehicle.drive.kind()?.chassis();
            if vehicle.z >= span[1] || vehicle.z + chassis.height <= span[0] {
                continue;
            }
            if vehicle.nearest(x, y) < radius {
                // A car may move onto a walker. Allow the walker to escape
                // that existing overlap; never take a step deeper into it.
                let distance = |point| {
                    let closest = vehicle.closest(point);
                    (point[0] - closest[0]).hypot(point[1] - closest[1])
                };
                if from.is_none_or(|[a, b, _]| distance(here) <= distance([a, b])) {
                    return None;
                }
            }
        }
        Some([x, y, floor])
    }

    /// Check the circle where a standing body's feet would be and return
    /// its actual height. Used for both actors before engaging.
    pub(super) fn stand(&self, at: [f32; 3], radius: f32) -> Option<[f32; 3]> {
        self.clear(at, radius, WALK_STEP, WALK_HEIGHT, None)
    }

    // Sample the full path, including the thin parts of a pole, wall or
    // kerb; the engine's stops() only checks occupation of its destination.
    fn walk(&self, from: [f32; 3], to: [f32; 2], radius: f32, throwing: bool) -> Option<[f32; 3]> {
        let (step, height) = if throwing {
            (THROW_STEP, THROW_HEIGHT)
        } else {
            (WALK_STEP, WALK_HEIGHT)
        };
        let [x, y, z] = from;
        if !to.into_iter().all(f32::is_finite) || to[0].abs().max(to[1].abs()) > movement::HALF {
            return None;
        }
        let mut last = if throwing {
            self.clear(from, radius, step, height, None)?
        } else {
            let (floor, _) = self.support(from, radius, step)?;
            [x, y, floor]
        };
        let [dx, dy] = [to[0] - x, to[1] - y];
        let count = (dx.hypot(dy) / SAMPLE.min(radius)).ceil().max(1.) as u32;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            let next = [x + dx * t, y + dy * t, last[2]];
            last = self.clear(next, radius, step, height, (!throwing).then_some(last))?;
            if throwing && (last[2] - z).abs() > THROW_STEP {
                return None;
            }
        }
        Some(last)
    }

    /// Every intermediate step has supporting ground and body clearance.
    /// The returned point is the requested destination on its actual floor.
    pub(super) fn sweep(&self, from: [f32; 3], to: [f32; 2], radius: f32) -> Option<[f32; 3]> {
        self.walk(from, to, radius, false)
    }

    /// Direct approach between two grounded actors on the same street
    /// level. Check sight as well as the path, so a barred gap cannot be
    /// treated as a target merely because its endpoints both have floors.
    pub(super) fn connect(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> bool {
        let Some(start) = self.stand(from, radius) else {
            return false;
        };
        let Some(end) = self.stand(to, radius) else {
            return false;
        };
        if (start[2] - end[2]).abs() > WALK_STEP
            || !self
                .sweep(start, [end[0], end[1]], radius)
                .is_some_and(|at| (at[2] - end[2]).abs() <= 0.02)
        {
            return false;
        }
        let a = [start[0], start[1], start[2] + 1.0];
        let b = [end[0], end[1], end[2] + 1.0];
        let delta = std::array::from_fn(|i| b[i] - a[i]);
        let distance = delta.iter().map(|v| v * v).sum::<f32>().sqrt();
        distance < 0.001
            || !self.movement.screened_by_earth(a, b)
                && self
                    .solids
                    .raycast(&Ray::new(a, delta, distance).mask(OBSTACLES | LAYER_FLOOR))
                    .is_none()
    }

    /// Verify the particular swept run-out of a throw. Clearance extends
    /// above the lifted receiver and near the floor of the landing.
    pub(super) fn throw_clear(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> bool {
        self.walk(from, [to[0], to[1]], radius, true)
            .is_some_and(|at| (at[2] - to[2]).abs() <= THROW_STEP)
    }

    /// Advance an off-route pedestrian toward its target. Choose a side
    /// when blocked, retain it around corners, and resume the direct route
    /// once the forward look-ahead is clear. All candidate steps use the
    /// same footprint and support as a standing attack.
    pub(super) fn steer(
        &self,
        from: [f32; 3],
        goal: [f32; 2],
        speed: f32,
        dt: f32,
        radius: f32,
        side: &mut i8,
    ) -> [f32; 3] {
        let [dx, dy] = [goal[0] - from[0], goal[1] - from[1]];
        let distance = dx.hypot(dy);
        let stride = (speed * dt).min(distance);
        if !distance.is_finite() || !stride.is_finite() || stride <= 0.001 {
            return from;
        }
        let way = [dx / distance, dy / distance];
        let point = |angle: f32, length: f32| {
            let (s, c) = angle.sin_cos();
            [
                from[0] + length * (c * way[0] - s * way[1]),
                from[1] + length * (s * way[0] + c * way[1]),
            ]
        };
        let step = |angle| self.sweep(from, point(angle, stride), radius);
        let look = distance.min(0.8).max(stride);
        if *side == 0 || self.sweep(from, point(0., look), radius).is_some() {
            if let Some(next) = step(0.) {
                *side = 0;
                return next;
            }
        }

        let detour = |side: i8| {
            (1..=6).find_map(|n| {
                let angle = f32::from(side) * n as f32 * FRAC_PI_6;
                step(angle).map(|next| (n, next))
            })
        };
        if *side == 0 {
            match (detour(1), detour(-1)) {
                (Some((left, next)), Some((right, _))) if left <= right => {
                    *side = 1;
                    return next;
                }
                (_, Some((_, next))) => {
                    *side = -1;
                    return next;
                }
                (Some((_, next)), None) => {
                    *side = 1;
                    return next;
                }
                _ => {}
            }
        } else if let Some((_, next)) = detour(*side) {
            return next;
        } else {
            *side = -*side;
            if let Some((_, next)) = detour(*side) {
                return next;
            }
        }
        from
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game::collide::Collider;

    const CITY: PitRoomContext = PitRoomContext {
        seed: rooms::DEFAULT_SEED,
        x: 20,
        y: -60,
    };

    #[test]
    fn market_sidewalks_and_crosswalks_allow_local_fights() {
        let room = RoomMovement::new(CITY);
        let solids = room.colliders();
        let footing = Footing::new(&room, &solids, &[]);
        // The population uses a north-south path at x≈4.1 and the
        // crosswalk at y=4.731. No full-room clearance is needed.
        let a = [4.11, 7.5, 0.];
        let b = [4.11, 8.7, 0.];
        assert!(footing.connect(a, b, 0.22));
        assert!(footing.throw_clear(a, b, 0.45));
        assert!(footing.connect([-3.5, 4.731, 0.], [3.5, 4.731, 0.], 0.22));

        // A parked car and a roadside fixture are still real obstacles.
        let car = room.parking().0[0];
        assert!(footing.stand([car.x, car.y, car.z], 0.29).is_none());
        let (_, x, y, _, _) = rooms::street::FITTINGS[0];
        assert!(footing.stand([x, y, 0.], 0.29).is_none());
        assert!(footing
            .stand([movement::HALF - 0.1, 0., 0.], 0.29)
            .is_none());
        assert!(!footing.connect([0., 0., 0.], [1., 0., 3.12], 0.22));
    }

    #[test]
    fn thin_walls_and_lifted_bodies_use_their_swept_clearance() {
        let room = RoomMovement::new(CITY);
        let mut solids = room.colliders();
        let a = [-1.2, 0., 0.];
        let b = [1.2, 0., 0.];
        solids.push(Collider::aabb([-0.04, -0.6], [0.04, 0.6], 2.).on_layers(rooms::LAYER_PIECE));
        let footing = Footing::new(&room, &solids, &[]);
        assert!(footing.stand(a, 0.29).is_some() && footing.stand(b, 0.29).is_some());
        assert!(!footing.connect(a, b, 0.22));
        assert!(!footing.throw_clear(a, b, 0.45));
        assert!(footing.sweep(a, [b[0], b[1]], 0.29).is_none());

        // A low ceiling can admit walking yet obstruct a lifted wrestler.
        let mut solids = room.colliders();
        solids.push_with_base(
            Collider::aabb([-0.4, -0.4], [0.4, 0.4], 2.3).on_layers(rooms::LAYER_PIECE),
            1.95,
        );
        let footing = Footing::new(&room, &solids, &[]);
        assert!(footing.connect(a, b, 0.22));
        assert!(!footing.throw_clear(a, b, 0.45));
    }

    #[test]
    fn driven_hulls_block_a_throw_and_walkers_steer_around_obstructions() {
        let room = RoomMovement::new(CITY);
        let mut car = room.parking().0[0];
        car.x = 0.;
        car.y = 0.;
        let traffic = [car];
        let solids = room.colliders();
        let footing = Footing::new(&room, &solids, &traffic);
        let a = [-3., 0., 0.];
        let b = [3., 0., 0.];
        assert!(!footing.connect(a, b, 0.22));
        assert!(!footing.throw_clear(a, b, 0.45));
        // When the driven vehicle moves away, the same crossing opens.
        let empty = Footing::new(&room, &solids, &[]);
        assert!(empty.connect(a, b, 0.22));

        let goal = [b[0], b[1]];
        let mut person = a;
        let mut side = 0;
        for _ in 0..360 {
            person = footing.steer(person, goal, 1.5, 1. / 30., 0.29, &mut side);
            assert!(footing.stand(person, 0.29).is_some());
            if (person[0] - goal[0]).hypot(person[1] - goal[1]) < 0.05 {
                break;
            }
        }
        assert!(
            (person[0] - goal[0]).hypot(person[1] - goal[1]) < 0.05,
            "{person:?}"
        );
    }

    #[test]
    fn the_rim_cannot_step_into_an_actual_trench() {
        let (xy, hole) = (-5..=5)
            .flat_map(|x| (-5..=5).map(move |y| (x, y)))
            .find_map(|xy| {
                rooms::room_holes(rooms::DEFAULT_SEED, xy)
                    .first()
                    .copied()
                    .map(|h| (xy, h))
            })
            .expect("seeded trench");
        let room = RoomMovement::new(PitRoomContext {
            x: xy.0,
            y: xy.1,
            ..CITY
        });
        let solids = room.colliders();
        let footing = Footing::new(&room, &solids, &[]);
        let point = [(hole.x0 + hole.x1) * 0.5, (hole.y0 + hole.y1) * 0.5, 0.];
        assert!(footing.stand(point, 0.29).is_none());
        assert!(!footing.throw_clear(point, point, 0.45));
    }
}
