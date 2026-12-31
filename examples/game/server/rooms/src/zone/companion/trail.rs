//! Room-local feet for the three ground companions. A player can sprint
//! around a corner faster than a follower can turn. Keep a short trail of
//! known walkable points so the animal can take the same doorway.
use super::*;
use rooms::living::{MobSupport, SWIM};
use std::collections::VecDeque;

type Point = [f32; 2];

pub(super) struct Field<'a> {
    pub movement: &'a RoomMovement,
    pub landscape: &'a landscape::Landscape,
    pub solids: &'a Colliders,
}

pub(super) struct Trail {
    at: Point,
    heading: f32,
    speed: f32,
    size: Size,
    reach: f32,
    support: MobSupport,
    contact: Option<landscape::MobContact>,
    steps: VecDeque<Point>,
}

#[derive(Clone, Copy)]
struct Size {
    radius: f32,
    height: f32,
    heel: f32,
}

impl Size {
    fn of(kind: u8) -> Self {
        match kind {
            CAT => Self {
                radius: 0.16,
                height: 0.44,
                heel: 0.95,
            },
            DOG => Self {
                radius: 0.26,
                height: 0.88,
                heel: 1.21,
            },
            _ => Self {
                radius: 0.28,
                height: 0.99,
                heel: 1.28,
            },
        }
    }
}

fn distance([x, y]: Point, b: Point) -> f32 {
    (b[0] - x).hypot(b[1] - y)
}

fn toward([x, y]: Point, to: Point, t: f32) -> Point {
    [x + t * (to[0] - x), y + t * (to[1] - y)]
}

/// Two heel positions and a single-file position for narrow passages.
fn stations(s: MoveState, face: f32, heel: f32) -> [Point; 3] {
    let (sin, cos) = face.sin_cos();
    let flank = |side: f32| [s.x + sin * side - cos * 0.36, s.y - cos * side - sin * 0.36];
    [
        flank(heel),
        flank(-heel),
        [s.x - cos * heel, s.y - sin * heel],
    ]
}

/// What paws stand on. Unlike a mob an animal gets up on stones, as its owner does.
fn paw_floor(ground: &Colliders, at: Point, feet: f32) -> Option<f32> {
    let stone = ground.ground_below(at, feet + rooms::STONE_STEP, rooms::STREET_SOLIDS);
    let floor = rooms::floor_from(ground, at, feet)?;
    Some(stone.map_or(floor, |stone| floor.max(stone.height)))
}

fn footing(ground: &Colliders, at: Point, feet: f32) -> f32 {
    paw_floor(ground, at, feet).unwrap_or(0.)
}

// Only a roof can be passed underneath. Limiting the height of the
// entire query would let a paw enter the high end of a solid slope.
fn paw_step(ground: &Colliders, next: Point, z: f32) -> Option<f32> {
    paw_floor(ground, next, z).filter(|&floor| floor <= z + 0.34 && z - floor <= 0.78)
}

impl Field<'_> {
    /// Sweep in increments smaller than the smallest paw capsule. The room
    /// bed includes stairs, whereas the ray world adds walls, parked cars,
    /// loose stones, pillars and the sides of doorways.
    fn walk(&self, from: Point, to: Point, size: Size, feet: f32) -> (Point, f32) {
        let ground = self.movement.ground();
        let mut prev = from;
        let mut z = footing(ground, from, feet);
        let pieces = (distance(from, to) / 0.15).ceil() as u32;
        for i in 1..=pieces {
            let next = toward(from, to, i as f32 / pieces as f32);
            let Some(floor) = paw_step(ground, next, z) else {
                break;
            };
            if self.solids.stops(
                prev,
                next,
                size.radius,
                // What is lower it steps on.
                [z + rooms::STONE_STEP, z + size.height],
                rooms::LAYER_SOLID | rooms::STREET_SOLIDS,
            ) || self
                .movement
                .tread_at(prev, next, size.radius, z, size.height)
                != next
            {
                break;
            }
            prev = next;
            z = floor;
        }
        (prev, z)
    }

    /// The walk sweep fits the shoulders. At heel, keep enough space
    /// beyond them for the muzzle. A short ray at chin height sees the
    /// end of a slope without treating what it can climb as a wall.
    fn at_heel(&self, spot: Point, face: f32, size: Size, reach: f32, feet: f32) -> Point {
        let z = footing(self.movement.ground(), spot, feet);
        let (sin, cos) = face.sin_cos();
        let room = reach + 0.055;
        let ray = Ray::new(
            [spot[0], spot[1], z + size.height * 0.49],
            [cos, sin, 0.],
            room,
        )
        .mask(rooms::LAYER_SOLID | rooms::STREET_SOLIDS);
        let Some(hit) = self.solids.raycast(&ray) else {
            return spot;
        };
        if distributed_game::collide::walkable(hit.normal) {
            return spot;
        }
        let back = room - hit.distance;
        [spot[0] - cos * back, spot[1] - sin * back]
    }

    fn reached(&self, from: Point, to: Point, size: Size, feet: f32) -> Option<f32> {
        let (at, z) = self.walk(from, to, size, feet);
        (distance(at, to) < 0.005).then_some(z)
    }

    fn open(&self, from: Point, to: Point, size: Size, feet: f32) -> bool {
        self.reached(from, to, size, feet).is_some()
    }
}

impl Trail {
    pub fn start(field: &Field<'_>, s: MoveState, face: f32, kind: u8) -> Self {
        Self::arrive(field, s, face, kind, None)
    }

    pub fn arrive(
        field: &Field<'_>,
        s: MoveState,
        face: f32,
        kind: u8,
        pose: Option<GroundPose>,
    ) -> Self {
        let size = Size::of(kind);
        let reach = strike_reach(kind);
        let home = [s.x, s.y];
        // A nearby follower shares the strip of walkable ground in the
        // doorway. Keep its gait there, but do not resume a distant charge
        // or jump a new wall to reach the old position.
        let carried = pose.and_then(|p| {
            let at = [s.x + p.offset[0], s.y + p.offset[1]];
            if distance(home, at) > 2.8 {
                return None;
            }
            let mut z = field.reached(home, at, size, s.z)?;
            // Preserve a running stride through the doorway. A stopped
            // animal may now face a wall that the old room could not see.
            let rest = if p.speed == 0. {
                field.at_heel(at, p.yaw, size, reach, z)
            } else {
                at
            };
            if rest != at {
                if distance(home, rest) > 2.8 {
                    return None;
                }
                z = field.reached(home, rest, size, s.z)?;
            }
            Some((rest, z, p.yaw, p.speed.min(10.5)))
        });
        let (at, z, heading, speed) = carried.unwrap_or_else(|| {
            let (at, z) = stations(s, face, size.heel)
                .into_iter()
                .map(|p| field.at_heel(p, face, size, reach, s.z))
                .find_map(|p| field.reached(home, p, size, s.z).map(|z| (p, z)))
                .unwrap_or((home, s.z));
            (at, z, face, 0.)
        });
        let mut trail = Self {
            at,
            heading,
            size,
            reach,
            speed,
            support: MobSupport {
                z,
                ..Default::default()
            },
            contact: None,
            steps: VecDeque::from([home]),
        };
        trail.settle(field);
        trail
    }

    /// A charge can change the bed without moving the animal.
    pub fn ground_changed(&mut self, field: &Field<'_>) {
        self.contact = None;
        self.settle(field);
    }

    fn settle(&mut self, field: &Field<'_>) {
        self.support = field.landscape.mob_support_from(
            self.at,
            || footing(field.movement.ground(), self.at, self.support.z),
            self.size.height,
            &mut self.contact,
        );
    }

    pub fn pose(&self, state: MoveState, guard: u8) -> GroundPose {
        GroundPose {
            offset: [
                self.at[0] - state.x,
                self.at[1] - state.y,
                self.support.z - state.z,
            ],
            yaw: self.heading,
            speed: self.speed,
            swimming: self.support.travel == SWIM,
            guard,
        }
    }

    pub fn remember(&mut self, field: &Field<'_>, s: MoveState, face: f32, kind: u8) -> bool {
        let home = [s.x, s.y];
        // A spawn or transfer builds a new local path. Never sweep a
        // teleport through the room or keep an attack from the old site.
        if distance(self.at, home) > 10. || (s.z - self.support.z).abs() > 10. {
            *self = Self::start(field, s, face, kind);
            return false;
        }
        if self.steps.back().is_none_or(|&p| distance(p, home) > 0.28) {
            if self.steps.len() == 36 {
                self.steps.pop_front();
            }
            self.steps.push_back(home);
        }
        true
    }

    fn advance(&mut self, field: &Field<'_>, to: Point, dt: f32) {
        let (next, z) = field.walk(self.at, to, self.size, self.support.z);
        self.speed = distance(self.at, next) / dt;
        self.at = next;
        // Several legal steps can climb more than one step above the
        // starting point. Re-sampling there would select the tunnel bed.
        self.support.z = z;
        self.settle(field);
    }

    /// Turn along the short arc and return how much of it is left.
    /// At heel the paws can finish turning without any translation.
    fn turn(&mut self, yaw: f32, dt: f32) -> f32 {
        if self.heading == yaw {
            return 0.;
        }
        let (s, c) = (yaw - self.heading).sin_cos();
        let delta = s.atan2(c);
        let limit = 9. * dt;
        let remaining = delta - delta.clamp(-limit, limit);
        self.heading = yaw - remaining;
        remaining.abs()
    }

    // Let the animal come to the hand on its current side. Both walks
    // have to be clear. A wall between the two must block a greeting
    // even when the animal can reach the spot on its own.
    pub fn greet(
        &mut self,
        field: &Field<'_>,
        s: MoveState,
        face: f32,
        kind: u8,
        elapsed: u16,
    ) -> bool {
        let (sin, cos) = face.sin_cos();
        let home = [s.x, s.y];
        let side = (self.at[0] - s.x) * sin - (self.at[1] - s.y) * cos;
        if side.abs() < 0.34 || (face - self.heading).cos() < 0.55 || self.support.travel == SWIM {
            return false;
        }
        let (across, ahead, turn) = match kind {
            CAT => (0.575, 0., 0.24),
            GOAT => (0.89, -0.083, 0.21),
            _ => (0.796, -0.038, 0.27),
        };
        let sign = side.signum();
        let yaw = face + sign * turn;
        let spot = [
            s.x + sin * across * sign + cos * ahead,
            s.y - cos * across * sign + sin * ahead,
        ];
        let d = distance(self.at, spot);
        if d > 0.82
            || (self.support.z - s.z).abs() > 0.13
            || (footing(field.movement.ground(), spot, s.z) - s.z).abs() > 0.1
            || field.at_heel(spot, yaw, self.size, self.reach, s.z) != spot
            || !field.open(home, spot, self.size, s.z)
            || !field.open(self.at, spot, self.size, self.support.z)
        {
            return false;
        }
        let dt = f32::from(elapsed.min(9)) * movement::DT;
        self.turn(yaw, dt);
        let speed = (d * 7.5).min(1.19).min(self.speed + 13. * dt);
        let t = if d < 0.012 {
            1.
        } else {
            (speed * dt / d).min(1.)
        };
        self.advance(field, toward(self.at, spot, t), dt);
        self.support.travel != SWIM
    }

    pub fn follow(&mut self, field: &Field<'_>, s: MoveState, face: f32, elapsed: u16) {
        let home = [s.x, s.y];
        let dt = f32::from(elapsed.min(9)) * movement::DT;
        let open = |point| field.open(self.at, point, self.size, self.support.z);
        // An about-face swaps the two sides. Stay on the nearer side
        // instead of passing through the owner's legs on every turn.
        let mut spots = stations(s, face, self.size.heel);
        if distance(self.at, spots[1]) < distance(self.at, spots[0]) {
            spots.swap(0, 1);
        }
        // Query only the first choice on the common clear path. The
        // corrected spot must still pass the same two walk sweeps.
        let mut choices = spots
            .into_iter()
            .map(|p| field.at_heel(p, face, self.size, self.reach, s.z))
            .peekable();
        // At rest, refresh water and ice but avoid sweeping the whole
        // formation on every tick in a room full of stationary players.
        if choices
            .peek()
            .is_some_and(|&p| distance(self.at, p) < 0.016)
        {
            self.speed = 0.;
            self.turn(face, dt);
            self.settle(field);
            return;
        }
        // Never choose a formation point through a wall from the player.
        // Try the other side and then the space directly behind when
        // close. A distant animal need only sweep the first approach
        // before resorting to the owner's trail around obstructions.
        let d = distance(self.at, home);
        let count = if d < 2.5 { spots.len() } else { 1 };
        let target = if let Some(spot) = choices
            .take(count)
            .find(|&p| field.open(home, p, self.size, s.z) && open(p))
        {
            spot
        } else if open(home) {
            toward(self.at, home, (1. - 0.82 / d.max(0.01)).max(0.))
        } else {
            self.steps
                .iter()
                .rev()
                .copied()
                .find(|&p| open(p))
                .unwrap_or(home)
        };
        let d = distance(self.at, target);
        // The return path after a hit often starts almost straight
        // behind the animal. Set the feet first, then open the stride
        // as the hips come around. Keep the swept path to the waypoint.
        let t = if d < 0.016 {
            self.turn(face, dt);
            0.
        } else if (d < 0.39 || (d < 0.56 && s.vx.hypot(s.vy) < 0.12))
            && self.speed < 1.6
            && (self.heading - face).cos() > 0.84
        {
            // At a standstill allow the full diagonal step from a hand
            // back to heel. An about-face and back turns the animal away
            // from a second invitation and makes the paws scramble.
            self.turn(face, dt);
            let speed = (6.1 * d).min(1.4).min(self.speed + 33. * dt);
            (speed * dt / d).min(1.)
        } else {
            let yaw = (target[1] - self.at[1]).atan2(target[0] - self.at[0]);
            let remaining = self.turn(yaw, dt);
            let align = (1. - (remaining / 1.21).powi(2)).max(0.);
            let max = (10.5 * self.support.pace).max(5.) * align;
            let speed = (6.1 * d).min(max).min(self.speed + 33. * dt);
            (speed * dt / d).min(1.)
        };
        self.advance(field, toward(self.at, target, t), dt);
    }

    fn gap(&self, m: &Mob) -> f32 {
        distance(self.at, [m.x, m.y]) - tier_stats(m.tier).3 - self.reach
    }

    // A mob can run into us during the windup. Make space for the head
    // or paw instead of diving through the target. The usual sweep in
    // advance() still limits any step back against a wall.
    fn contact(&self, m: &Mob) -> Point {
        let to = [m.x, m.y];
        let d = distance(self.at, to);
        let reach = tier_stats(m.tier).3 + self.reach;
        if d < 0.001 {
            let (s, c) = self.heading.sin_cos();
            [self.at[0] - reach * c, self.at[1] - reach * s]
        } else {
            toward(self.at, to, 1. - reach / d)
        }
    }

    /// The owner and the pet must both have a clear approach. A ray at
    /// biting height catches a sill that the player's eye ray could clear.
    pub fn can_reach(&self, field: &Field<'_>, m: &Mob) -> bool {
        let at = [
            self.at[0],
            self.at[1],
            self.support.z + self.size.height * 0.73,
        ];
        let dir = [
            m.x - at[0],
            m.y - at[1],
            m.support.z + self.size.height * 0.70 - at[2],
        ];
        let len = dir[0].hypot(dir[1]).hypot(dir[2]);
        len <= 9.8
            && dir[2].abs() < 1.1
            && (len < 0.01
                || field
                    .solids
                    .raycast(&Ray::new(at, dir, len).mask(LASER_MASK))
                    .is_none())
            && (self.gap(m) <= 0.
                || field.open(self.at, self.contact(m), self.size, self.support.z))
    }

    pub fn rush(&mut self, field: &Field<'_>, m: &Mob, before: u8, elapsed: u16) -> bool {
        let dt = f32::from(elapsed) * movement::DT;
        let remaining = f32::from(before - CONTACT);
        let t = (f32::from(elapsed) / remaining).min(1.);
        self.advance(field, toward(self.at, self.contact(m), t), dt);
        self.heading = (m.y - self.at[1]).atan2(m.x - self.at[0]);
        if t == 1. {
            // Feet hold here for the impact. The return starts at rest
            // even if the approach used the full speed of a charge.
            self.speed = 0.;
        }
        self.gap(m) < 0.02
    }
}

#[test]
fn paws_can_pass_under_a_roof_but_not_under_a_ramp() {
    use distributed_game::collide::{Collider, Uphill};

    let mut ground = Colliders::new()
        .with(Collider::aabb([-5., -2.], [5., 2.], 0.).on_layers(rooms::LAYER_FLOOR))
        .with(Collider::ramp([-4., -1.], [0., 1.], 2., Uphill::PosX).on_layers(rooms::LAYER_SOLID));
    ground.push_with_base(
        Collider::aabb([1., -1.], [4., 1.], 2.8).on_layers(rooms::LAYER_SOIL),
        2.3,
    );
    assert_eq!(paw_step(&ground, [-0.1, 0.], 0.), None);
    assert!((paw_step(&ground, [-3.5, 0.], 0.).unwrap() - 0.25).abs() < 1e-6);
    assert_eq!(paw_step(&ground, [2., 0.], 0.), Some(0.));
    assert_eq!(paw_step(&ground, [2., 0.], 2.7), Some(2.8));
    assert_eq!(paw_step(&ground, [4.1, 0.], 2.8), None);
}

#[test]
fn a_long_stride_up_a_tunnel_roof_keeps_the_floor_it_reached() {
    let ctx = PitRoomContext {
        seed: rooms::DEFAULT_SEED,
        x: 12,
        y: -5,
    };
    let mut movement = RoomMovement::new(ctx);
    let height = floor_from(movement.ground(), [-6., 4.5], f32::INFINITY);
    let cut = movement
        .plan_bore(
            [-6., 4.5, height],
            [0., 1., 0.],
            false,
            &movement.colliders(),
        )
        .unwrap();
    movement.set_cuts(cut.cuts);
    let field = Field {
        movement: &movement,
        landscape: &landscape::Landscape::new(ctx, &rooms::pit_room(&ctx), &movement, 0),
        solids: &movement.colliders(),
    };
    let from = [-9.75, 8.25];
    let to = [-7.25, 8.25];
    let z = floor_from(movement.ground(), from, f32::INFINITY);
    let roof = floor_from(movement.ground(), to, f32::INFINITY);
    assert!(roof - z > 0.36 && floor_from(movement.ground(), to, z) < roof - 1.);
    let owner = MoveState {
        x: from[0],
        y: from[1],
        z,
        ..Default::default()
    };
    let arrive = |offset| {
        Trail::arrive(
            &field,
            owner,
            0.,
            DOG,
            Some(GroundPose {
                offset: [offset, 0., 0.],
                speed: 9.,
                yaw: 0.,
                guard: 0,
                swimming: false,
            }),
        )
    };
    let mut dog = arrive(0.);
    dog.advance(&field, to, 9. * movement::DT);
    for trail in [dog, arrive(to[0] - from[0])] {
        assert_eq!(trail.at, to);
        assert_eq!(trail.support.z, roof);
    }
}

/// Whoever goes up some steps has their animal beside or behind them at the top.
#[test]
fn animals_follow_up_a_flight_of_steps() {
    use distributed_game_world::masonry::{Building, StepsKind};
    let mut flights = 0;
    for x in -6..6 {
        let ctx = PitRoomContext {
            seed: rooms::DEFAULT_SEED,
            x,
            y: 1,
        };
        let movement = RoomMovement::new(ctx);
        let layout = rooms::pit_room(&ctx);
        let field = Field {
            movement: &movement,
            landscape: &landscape::Landscape::new(ctx, &layout, &movement, 0),
            solids: &movement.colliders(),
        };
        for site in rooms::village::steps(&layout) {
            let Building::Steps(steps) = site.what else {
                panic!("{site:?}");
            };
            let [wide, deep, high] = steps.size.map(|v| f32::from(v) * 1e-3);
            if steps.kind != StepsKind::Flight || wide.min(deep) < 2.6 {
                continue;
            }
            flights += 1;
            let [dx, dy] = rooms::ruin::Site::facing(site.turn);
            let owner = |t: f32| {
                let at = [site.at[0] + t * dx, site.at[1] + t * dy];
                let z = footing(movement.ground(), at, high);
                MoveState {
                    x: at[0],
                    y: at[1],
                    z,
                    vx: -5. * dx,
                    vy: -5. * dy,
                    ..Default::default()
                }
            };
            let (from, to) = (0.5 * deep + 1.5, 0.3 - 0.5 * deep);
            let face = (-dy).atan2(-dx);
            for kind in [CAT, DOG, GOAT] {
                let mut trail = Trail::start(&field, owner(from), face, kind);
                for i in 0..200 {
                    let t = (from - i as f32 * 0.15).max(to);
                    trail.remember(&field, owner(t), face, kind);
                    trail.follow(&field, owner(t), face, 1);
                }
                let [x, y] = trail.at;
                let far = (x - site.at[0]) * dx + (y - site.at[1]) * dy - to;
                assert!(far < 1.9, "{ctx:?} {steps:?} {kind}: {far}");
                assert_eq!(trail.support.z, footing(movement.ground(), trail.at, high));
                assert!(trail.support.z > 0.3 * high, "{:?}", trail.support);
            }
        }
    }
    assert!(flights > 2, "{flights}");
}
