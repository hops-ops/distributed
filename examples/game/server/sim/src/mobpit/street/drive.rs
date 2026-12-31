//! A vehicle occupies a rounded footprint swept between consecutive poses.
//! A pavement edge is a material transition. Walls, posts, other traffic and
//! the actual terrain decide what a vehicle can touch or drive over.
use super::super::{
    drainage::REEF_FLOOR, DOOR_HALF, GRAVITY, GROUND_MASK, LAYER_FIXTURE, LAYER_SOIL, STEP_UP,
    TERRAIN_CELL, WALL_HEIGHT,
};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Obstacle {
    Fixture(usize),
    Structure,
    Parked(Vehicle),
    Solid,
}

#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub obstacle: Obstacle,
    pub at: [f32; 3],
    /// Direction of travel, even for a glancing strike.
    pub direction: [f32; 2],
    /// Closing speed along the contact normal, in m/s.
    pub speed: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    obstacle: Obstacle,
    at: [f32; 3],
    normal: [f32; 2],
}

fn unit([x, y]: [f32; 2]) -> [f32; 2] {
    let d = length(x, y).max(0.0001);
    [x / d, y / d]
}

impl Contact {
    fn impact(self, next: PitState) -> Impact {
        let [nx, ny] = self.normal;
        // Catching a moving cab from behind is a smaller impact than
        // meeting the same car head-on at the same road speed.
        let [ox, oy] = match self.obstacle {
            Obstacle::Parked(other) => other.road_velocity(),
            _ => [0., 0.],
        };
        Impact {
            obstacle: self.obstacle,
            at: self.at,
            direction: unit([next.vx, next.vy]),
            speed: (-((next.vx - ox) * nx + (next.vy - oy) * ny)).max(0.),
        }
    }

    fn rebound(self, v: Vehicle, next: PitState) -> PitState {
        let [nx, ny] = self.normal;
        let normal = next.vx * nx + next.vy * ny;
        let tangent = next.vy * nx - next.vx * ny;
        let along = (tangent.abs() - 0.23 * (-normal).max(0.)).max(0.) * tangent.signum();
        let bounce = normal.max(0.) + (-normal - 2.5).max(0.) * 0.14;
        let vx = nx * bounce - ny * along;
        let vy = ny * bounce + nx * along;
        let mut drive = Drive(next.drive).with_yaw(v.drive.yaw());
        drive.0 |= 1 << 29;
        if normal < -4. {
            drive.0 |= 1 << 31;
        }
        PitState {
            x: v.x + vx * DT,
            y: v.y + vy * DT,
            vx,
            vy,
            drive: drive.0,
            cd: 0,
            buf: 0,
            ..next
        }
    }
}

impl Vehicle {
    /// Distance from the centre line of this body to a target, for
    /// pedestrian collision and bumper-to-bumper contact.
    pub fn closest(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [fx, fy] = self.drive.axis();
        let s = self.drive.kind().unwrap().chassis();
        let half = s.half - s.width;
        self.point(
            ((x - self.x) * fx + (y - self.y) * fy).clamp(-half, half),
            0.,
        )
    }

    /// Faster/larger vehicles can shear the anchor of a heavy post.
    pub fn breaks(self, hit: Impact) -> bool {
        let Obstacle::Fixture(i) = hit.obstacle else {
            return false;
        };
        let anchor = match FITTINGS[i].0 {
            Fitting::Utility => 4.5,
            Fitting::Light | Fitting::Hydrant => 3.,
            Fitting::Stop => 1.8,
            Fitting::Bin => 1.1,
        };
        let mass = match self.drive.kind().unwrap() {
            Kind::Truck => 1.4,
            Kind::Car => 1.,
            Kind::Motorcycle | Kind::Moped => 0.61,
            _ => 0.35,
        };
        hit.speed * mass >= anchor
    }
}

impl RoomMovement {
    fn road_height(&self, [x, y]: [f32; 2], z: f32, water: living::WaterContact) -> f32 {
        let floor = self
            .ground
            .ground_at([x, y], GROUND_MASK)
            .map_or(REEF_FLOOR, |g| g.height);
        let deck = self
            .ground
            .ground_below([x, y], z + STEP_UP, LAYER_PIECE | LAYER_SOIL)
            .map_or(floor, |g| g.height.max(floor));
        if water.solid {
            deck.max(self.dry.level([x, y], water.level))
        } else {
            deck
        }
    }

    pub(super) fn road_surface(
        &self,
        v: Vehicle,
        speed: f32,
        water: living::WaterContact,
    ) -> motion::Surface {
        let bed = self.ground.ground_at([v.x, v.y], GROUND_MASK);
        let [u, w] = v.drive.axis();
        let paved = (!self.layout.city.is_empty() && !self.excavation.disturbed(v.x, v.y))
            || v.z > bed.map_or(REEF_FLOOR, |b| b.height) + STEP_UP;
        let level = self.dry.level([v.x, v.y], water.level);
        let ice = water.solid && v.z <= level + 0.03;
        let depth = (level - v.z).clamp(0., 1.);
        let downhill = bed.map_or(0., |g| (u * g.normal[0] + w * g.normal[1]) * 8.);
        if ice {
            return motion::Surface {
                grip: 0.23,
                drag: 0.,
                downhill: 0.,
                loose: false,
            };
        }
        let rough = if paved { 0. } else { 0.14 };
        let loose = !paved && depth <= 0.012;
        let rut_drag = if loose {
            4. * self.excavation.ruts.support(v)
        } else {
            0.
        };
        motion::Surface {
            grip: 1. - rough * 2.15 - 0.21 * depth,
            drag: rough + rut_drag + depth * (0.22 + 0.18 * speed),
            downhill: if paved { 0. } else { downhill },
            loose,
        }
    }

    fn settle_vehicle(
        &self,
        state: PitState,
        mut next: PitState,
        water: living::WaterContact,
    ) -> PitState {
        let mut z = self.road_height([next.x, next.y], state.z, water);
        if !self.excavation.ruts.is_empty()
            && z >= self.dry.level([next.x, next.y], water.level) + 0.01
            && self
                .ground
                .ground_at([next.x, next.y], GROUND_MASK)
                .is_some_and(|bed| (z - bed.height).abs() < 0.01)
        {
            if let Some(v) = Vehicle::of(next) {
                z -= self.excavation.ruts.support(v);
            }
        }
        let fall = (state.vz - GRAVITY * DT).max(-15.5);
        if z >= state.z + fall * DT || (state.grounded() && z >= state.z - STEP_UP) {
            next.z = z;
            next.vz = 0.;
            next.air = 0;
        } else {
            next.z = state.z + fall * DT;
            next.vz = fall;
            next.air = state.air.saturating_add(1);
        }
        canonicalize(next)
    }

    /// Walk clear of the parked footprint, trying both doors before the
    /// ends. The new footing may be higher or lower than the vehicle.
    pub fn leave_vehicle(&self, state: PitState) -> Option<PitState> {
        self.leave_on_side(state, Seat::of(state.travel).right(), None)
    }

    /// Stage the rider clear of the person opening the door. A rear
    /// passenger can be standing right where the driver normally lands.
    pub fn pull_out(&self, rider: PitState, actor: PitState) -> Option<PitState> {
        let v = Vehicle::under(rider)?;
        if !v.reachable(actor) {
            return None;
        }
        let [u, w] = v.drive.axis();
        let (x, y) = (actor.x - v.x, actor.y - v.y);
        let right = x * w > y * u;
        let door = Seat::of(rider.travel).doorway(v.drive.kind()?);
        let offset = x * u + y * w - door;
        let away = if offset < -0.03 { 0.88 } else { -0.88 };
        for along in [door, door + away, door - away] {
            if (along - door - offset).abs() < 0.8 {
                continue;
            }
            if let Some(exit) = self.leave_on_side(rider, right, Some(along)) {
                let gap = length(actor.x - exit.x, actor.y - exit.y);
                if (0.8..=2.15).contains(&gap) {
                    return Some(exit);
                }
            }
        }
        None
    }

    pub(super) fn leave_on_side(
        &self,
        state: PitState,
        right: bool,
        landing: Option<f32>,
    ) -> Option<PitState> {
        let v = Vehicle::under(state)?;
        let kind = v.drive.kind()?;
        let s = kind.chassis();
        let seat = Seat::of(state.travel);
        let side = (s.width + 0.58) * if right { -1. } else { 1. };
        let door = landing.unwrap_or_else(|| seat.doorway(kind));
        let end = s.half + 0.62;
        let water = living::WaterContact::decode(state.ambient);
        for (along, left) in [
            (door, side),
            (door, -side),
            (-end, 0.),
            (end, 0.),
            (-s.half * 0.6, side),
            (-s.half * 0.6, -side),
            (s.half * 0.6, side),
            (s.half * 0.6, -side),
            (end, side),
            (end, -side),
            (-end, side),
            (-end, -side),
        ] {
            let [x, y] = v.point(along, left);
            if x.abs().max(y.abs()) > HALF - 0.4 {
                continue;
            }
            let z = self.road_height([x, y], v.z, water);
            if (z - v.z).abs() > 1.5
                || self.ground.overlaps(
                    [x, y],
                    0.38,
                    [z + 0.10, z + 1.78],
                    LAYER_PIECE | LAYER_FIXTURE | LAYER_SOIL,
                )
                || self
                    .solids
                    .at([x, y])
                    .iter()
                    .any(|&(a, b, r)| length(x - a, y - b) < r + 0.4)
                || self.parking.0.iter().any(|other| {
                    !other.same_spot(v) && (other.z - z).abs() < 1.8 && other.nearest(x, y) < 0.42
                })
            {
                continue;
            }
            return Some(canonicalize(PitState {
                x,
                y,
                z,
                ambient: state.ambient,
                travel: (state.travel & living::LIFT) | living::USING,
                ..Default::default()
            }));
        }
        None
    }

    /// Authority consumes the impact once. Replaying the predicted input
    /// only needs the post-contact pose and never edits any world data.
    pub fn road_step(
        &self,
        state: PitState,
        input: PitInput,
    ) -> Option<(PitState, Option<Impact>)> {
        let use_key = input.buttons & PitInput::INTERACT != 0;
        let toggle = use_key && state.travel & living::USING == 0;
        let seat = Seat::of(state.travel);
        let travel = WHEELS
            | seat.bits()
            | (state.travel & living::LIFT)
            | if use_key { living::USING } else { 0 };
        let Some(v) = Vehicle::under(state) else {
            if !toggle || input.pull() {
                return None;
            }
            let v = self.parking.nearby(state)?;
            let seat = if v.locals & Seat::DRIVER.mask() == 0 {
                Seat::DRIVER
            } else {
                v.door(state, !v.locals)?
            };
            return Some((v.board(state, seat), None));
        };
        if let Some(motion) = Boarding::read(state.dash, state.cd, state.buf) {
            return Some((motion.step(self, PitState { travel, ..state }), None));
        }
        if toggle && state.grounded() && length(state.vx, state.vy) <= STOP {
            if let Some(exit) = self.leave_vehicle(state) {
                return Some((
                    Boarding::start(PitState { travel, ..state }, exit, true),
                    None,
                ));
            }
        }
        if seat.passenger() {
            return Some((PitState { travel, ..state }, None));
        }
        let water = living::WaterContact::decode(state.ambient);
        let surface = self.road_surface(v, length(state.vx, state.vy), water);
        let moving = v.roll(PitState { travel, ..state }, input, surface);
        let settle = |next| self.settle_vehicle(state, next, water);
        let next = settle(moving);
        let Some(contact) = self.sweep(v, next, None) else {
            return Some((next, None));
        };
        let hit = contact.impact(next);
        let dents = v.damage(hit.at, hit.speed, length(next.vx, next.vy));
        let next = PitState { dents, ..next };
        if v.breaks(hit) {
            let retained = if v.drive.kind()?.enclosed() {
                0.79
            } else {
                0.54
            };
            let through = settle(PitState {
                x: v.x + (next.x - v.x) * retained,
                y: v.y + (next.y - v.y) * retained,
                vx: next.vx * retained,
                vy: next.vy * retained,
                ..next
            });
            if self.sweep(v, through, Some(hit.obstacle)).is_none() {
                return Some((through, Some(hit)));
            }
        }
        let slide = settle(contact.rebound(v, next));
        if self.sweep(v, slide, None).is_none() {
            return Some((slide, Some(hit)));
        }
        let stop = settle(PitState {
            x: v.x,
            y: v.y,
            vx: 0.,
            vy: 0.,
            ..slide
        });
        Some((stop, Some(hit)))
    }

    fn sweep(&self, v: Vehicle, next: PitState, ignored: Option<Obstacle>) -> Option<Contact> {
        let s = v.drive.kind()?.chassis();
        let target = Drive(next.drive);
        let angle = (target.yaw() - v.drive.yaw() + PI).rem_euclid(TAU) - PI;
        let dx = next.x - v.x;
        let dy = next.y - v.y;
        let distance = length(dx, dy) + angle.abs() * s.half;
        let n = (distance / 0.14).ceil().max(1.) as u32;
        (1..=n).find_map(|i| {
            let t = i as f32 / n as f32;
            let at = Vehicle {
                taxi: None,
                drive: if i == n {
                    target
                } else {
                    target.with_yaw(v.drive.yaw() + angle * t)
                },
                x: v.x + dx * t,
                y: v.y + dy * t,
                z: v.z + (next.z - v.z) * t,
                dents: v.dents,
                locals: v.locals,
            };
            self.road_contact(v, at, s, ignored)
        })
    }

    // The index has already found a roof in reach. Measure the distance
    // to the union of its slabs so sliding past a joint isn't a new hit.
    fn soil_contact(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        radius: f32,
        span: [f32; 2],
        parked: bool,
    ) -> Option<Contact> {
        let bed = self.ground.terrain()?.samples();
        let cells = |v: f32| {
            let index = |x: f32| (x / TERRAIN_CELL).floor() as i32;
            index(v - radius)..=index(v + radius)
        };
        let closest = |[x, y]: [f32; 2]| {
            let mut distance = radius * radius;
            let mut face = None;
            for j in cells(y) {
                for i in cells(x) {
                    let corner = [i, j].map(|k| k as f32 * TERRAIN_CELL);
                    let Some(roof) = self
                        .excavation
                        .roofs_at(bed, corner)
                        .find(|roof| roof.base < span[1] && roof.top > span[0])
                    else {
                        continue;
                    };
                    let [a, b] = roof.corner;
                    let cx = x.clamp(a, a + TERRAIN_CELL);
                    let cy = y.clamp(b, b + TERRAIN_CELL);
                    let d2 = (x - cx).powi(2) + (y - cy).powi(2);
                    if d2 < distance {
                        distance = d2;
                        face = Some([cx, cy, roof.base.max(span[0])]);
                    }
                }
            }
            (distance, face)
        };
        let (distance, face) = closest(to);
        let at = face?;
        let (before, prior) = closest(from);
        if !parked && distance >= before {
            return None;
        }
        let normal = if distance > 0. {
            unit([to[0] - at[0], to[1] - at[1]])
        } else {
            let edge = prior.unwrap_or(at);
            unit([from[0] - edge[0], from[1] - edge[1]])
        };
        Some(Contact {
            obstacle: Obstacle::Solid,
            normal,
            at,
        })
    }

    pub(super) fn road_contact(
        &self,
        from: Vehicle,
        v: Vehicle,
        s: Chassis,
        ignored: Option<Obstacle>,
    ) -> Option<Contact> {
        // A predictor may still have the seat it just occupied in its
        // last parking report. Ignore that overlap while driving clear.
        let prior = from.probes(s);
        let span = [v.z + STEP_UP, v.z + s.height.max(1.67)];
        for ([a, b], p @ [x, y]) in prior.zip(v.probes(s)) {
            let circle = |cx: f32, cy: f32, r: f32, obstacle: Obstacle| {
                let dx = x - cx;
                let dy = y - cy;
                let d2 = dx * dx + dy * dy;
                if d2 >= (r + s.width).powi(2)
                    || (d2 >= (a - cx).powi(2) + (b - cy).powi(2) && from != v)
                {
                    return None;
                }
                let normal = unit([dx, dy]);
                Some(Contact {
                    obstacle,
                    normal,
                    at: [cx + r * normal[0], cy + r * normal[1], v.z + 0.55],
                })
            };
            if v.z < WALL_HEIGHT {
                // Only the solid span of a closed wall blocks wheels. An
                // open side and the middle door of a wall are both usable.
                for (coord, old, cross, plus, minus, axis) in
                    [(x, a, y, 1, 2, [1., 0.]), (y, b, x, 4, 8, [0., 1.])]
                {
                    let sign = coord.signum();
                    if coord.abs() > HALF - s.width
                        && coord.abs() > old.abs()
                        && cross.abs() > DOOR_HALF - s.width
                        && self.open & if coord > 0. { plus } else { minus } == 0
                    {
                        return Some(Contact {
                            obstacle: Obstacle::Solid,
                            normal: axis.map(|n| -n * sign),
                            at: [x, y, v.z + 0.55],
                        });
                    }
                }
            }
            if !self.layout.city.is_empty() {
                for (i, (_, cx, cy, r, h)) in FITTINGS.into_iter().enumerate() {
                    let post = Obstacle::Fixture(i);
                    if v.z < h && span[1] > 0. && Some(post) != ignored {
                        if let Some(hit) = circle(cx, cy, r, post) {
                            if self.damage.fallen(i).is_none() {
                                return Some(hit);
                            }
                        }
                    }
                }
            }
            for &(cx, cy, r) in self.solids.at(p) {
                if let Some(hit) = circle(cx, cy, r, Obstacle::Solid) {
                    return Some(hit);
                }
            }
            for &other in &self.parking.0 {
                if ignored == Some(Obstacle::Parked(other))
                    || (x - other.x).abs().max((y - other.y).abs()) > 4.
                    || v.z >= other.z + other.drive.kind()?.chassis().height
                    || other.z >= span[1]
                    || (v.drive.id() == other.drive.id() && from.overlaps(other))
                    || !v.blocked_by(Some(from), other)
                {
                    continue;
                }
                let [cx, cy] = other.closest(p);
                if let Some(mut hit) = circle(
                    cx,
                    cy,
                    other.drive.kind()?.chassis().width,
                    Obstacle::Parked(other),
                ) {
                    if hit.normal == [0.; 2] {
                        hit.normal = unit([from.x - other.x, from.y - other.y]);
                    }
                    return Some(hit);
                }
            }
            if self.excavation.has_gallery() && self.ground.overlaps(p, s.width, span, LAYER_SOIL) {
                if let Some(hit) = self.soil_contact([a, b], p, s.width, span, from == v) {
                    return Some(hit);
                }
            }
            if self.ground.stops([a, b], p, s.width, span, LAYER_PIECE)
                || (from == v && self.ground.overlaps(p, s.width, span, LAYER_PIECE))
            {
                // The broad phase uses the spatial index. Resolve the
                // closest point only on an actual hit so a bumper strikes
                // the precise member, including interior walls and stock.
                for solid in self.layout.city.iter().chain(&self.debris) {
                    if solid.base >= span[1]
                        || solid.top <= span[0]
                        || !self.damage.stands(solid.member)
                    {
                        continue;
                    }
                    let clamp =
                        |i: f32, j: f32| [i.clamp(solid.x0, solid.x1), j.clamp(solid.y0, solid.y1)];
                    let [cx, cy] = clamp(x, y);
                    let [ax, ay] = clamp(a, b);
                    let d = length(x - cx, y - cy);
                    if d < s.width && d < length(a - ax, b - ay) {
                        let normal = if d < 0.001 {
                            unit([a - x, b - y])
                        } else {
                            unit([x - cx, y - cy])
                        };
                        return Some(Contact {
                            obstacle: Obstacle::Structure,
                            normal,
                            at: [cx, cy, (v.z + 0.67).clamp(solid.base, solid.top)],
                        });
                    }
                }
                let normal = unit([a - x, b - y]);
                return Some(Contact {
                    obstacle: Obstacle::Structure,
                    normal,
                    at: [x - s.width * normal[0], y - s.width * normal[1], v.z + 0.57],
                });
            }
        }
        None
    }

    /// Transfer some momentum to a parked vehicle. Sweep the displaced
    /// hull too, so a pile-up cannot move a bike through a shop wall.
    pub fn shunt(&mut self, driver: Vehicle, hit: Impact) -> bool {
        let Obstacle::Parked(other) = hit.obstacle else {
            return false;
        };
        let Some(index) = self.parking.0.iter().position(|v| v.same_spot(other)) else {
            return false;
        };
        if hit.speed < 2. {
            return false;
        }
        let mass = |v: Vehicle| match v.drive.kind().unwrap() {
            Kind::Truck => 2.2,
            Kind::Car => 1.,
            Kind::Motorcycle | Kind::Moped => 0.18,
            _ => 0.06,
        };
        let transfer = mass(driver) / (mass(driver) + mass(other));
        let distance = ((hit.speed - 1.4) * transfer * 0.43).min(3.2);
        let mut pushed = other;
        let [dx, dy] = hit.direction;
        let spin = ((hit.at[0] - other.x) * dy - (hit.at[1] - other.y) * dx) * 0.18;
        let water = living::WaterContact::decode(0);
        for i in 1..=(distance / 0.09).ceil() as usize {
            let d = (i as f32 * 0.09).min(distance);
            let mut next = Vehicle {
                x: other.x + dx * d,
                y: other.y + dy * d,
                drive: other.drive.with_yaw(other.drive.yaw() + spin * d),
                ..other
            };
            next.z = self.road_height([next.x, next.y], pushed.z, water);
            if next.x.abs().max(next.y.abs()) > HALF + super::super::HYSTERESIS
                || self
                    .road_contact(
                        pushed,
                        next,
                        other.drive.kind().unwrap().chassis(),
                        Some(hit.obstacle),
                    )
                    .is_some()
            {
                break;
            }
            pushed = next;
        }
        pushed.dents = other.damage(hit.at, hit.speed, hit.speed);
        if pushed.same_spot(other) && pushed.dents == other.dents {
            return false;
        }
        pushed.end_service();
        self.parking.0[index] = pushed;
        let bytes = self.parking.pack();
        self.restore_parking(&bytes);
        true
    }
}

#[test]
fn glancing_rock_contact_keeps_speed_along_the_face() {
    let mut room = RoomMovement::new(PitRoomContext {
        seed: crate::mobpit::DEFAULT_SEED,
        x: 4,
        y: 0,
    });
    let bore = room
        .plan_bore([4.5, 4.5, 0.], [-1., 0., 0.], false, &room.colliders())
        .unwrap();
    room.set_cuts(bore.cuts);
    // The east lip of the retained road is at x = -0.5. A tall truck
    // sideswipes it while travelling across several half-metre joints.
    let chassis = Kind::Truck.chassis();
    let truck = Vehicle {
        drive: Drive::new(2, FRAC_PI_2, 0.),
        x: -0.5 + chassis.width + 0.01,
        y: 4.5,
        z: -2.8,
        dents: 0,
        locals: 0,
        taxi: None,
    };
    let next = PitState {
        drive: truck.drive.0,
        x: truck.x - 0.6 * DT,
        y: truck.y + 10. * DT,
        z: truck.z,
        vx: -0.6,
        vy: 10.,
        ..PitState::default()
    };
    let touch = room.sweep(truck, next, None).unwrap();
    assert_eq!(touch.obstacle, Obstacle::Solid);
    assert_eq!(touch.at[0], -0.5);
    assert!((touch.impact(next).speed - 0.6).abs() < 1e-5);
    let rebound = touch.rebound(truck, next);
    assert!(rebound.vx.abs() < 1e-5 && rebound.vy > 9.8);

    let inside = Vehicle { x: next.x, ..truck };
    assert!(room.road_contact(inside, inside, chassis, None).is_some());
    for dx in [0., 0.025] {
        let slide = Vehicle {
            x: inside.x + dx,
            y: next.y,
            ..inside
        };
        assert!(room.road_contact(inside, slide, chassis, None).is_none());
    }
}
