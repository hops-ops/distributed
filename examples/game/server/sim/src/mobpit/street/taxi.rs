//! Short local taxi routes use public streets and the service lanes behind
//! the shops. A circuit stays in a single authority. Its car is an ordinary
//! curb vehicle as soon as the driver leaves or somebody shunts it.
use super::*;

const RADIUS: f32 = 3.8;
const BEND: f32 = FRAC_PI_2 * RADIUS;
const ALLEY: f32 = 18.55;
const APPROACH: f32 = 7.38;

/// Centimetres along the line, tenths of a metre per second and tenths of
/// a second at the stop. The high bit of the speed byte lights the brakes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taxi {
    line: u8,
    along: u16,
    motion: u8,
    dwell: u8,
}

/// People give the street their position and velocity, never their identity.
#[derive(Debug, Clone, Copy)]
pub struct Walker {
    pub at: [f32; 2],
    pub velocity: [f32; 2],
}

/// A clockwise circuit around one or two rows of shops. Rotate the entire
/// route instead of treating northbound and eastbound turns differently.
#[derive(Clone, Copy)]
struct Circuit {
    quarter: u8,
    lane: f32,
    width: f32,
    depth: f32,
}

impl Circuit {
    fn new(line: u8) -> Self {
        let bits = line - 1;
        // A car or lorry in the curb lane leaves a single through lane.
        let lane = if bits & 8 == 0 { 1.02 } else { 0.06 };
        let depth = ALLEY - lane - 2. * RADIUS;
        let width = if bits & 4 == 0 {
            depth
        } else {
            2. * (ALLEY - RADIUS)
        };
        Self {
            quarter: bits & 3,
            lane,
            width,
            depth,
        }
    }

    fn length(self) -> f32 {
        2. * (self.width + self.depth) + 4. * BEND
    }

    fn stops(self) -> [f32; 2] {
        // Leave the whole zebra crossing clear. The second stop is on
        // the service lane, so through traffic can pass a loading cab.
        let a = ALLEY - RADIUS - APPROACH;
        [
            a,
            self.width + self.depth + 2. * BEND + a.min(self.width * 0.55),
        ]
    }

    fn sample(self, along: f32) -> ([f32; 2], f32, f32) {
        let mut left = along.rem_euclid(self.length());
        let (mut x, mut y) = (-ALLEY + RADIUS, -self.lane);
        let mut heading = 0.;
        let mut steering = 0.;
        for (i, (dx, dy, straight)) in [
            (1., 0., self.width),
            (0., -1., self.depth),
            (-1., 0., self.width),
            (0., 1., self.depth),
        ]
        .into_iter()
        .enumerate()
        {
            heading = -(i as f32) * FRAC_PI_2;
            x += dx * left.min(straight);
            y += dy * left.min(straight);
            if left <= straight {
                break;
            }
            left -= straight;
            let angle = left.min(BEND) / RADIUS;
            let forward = RADIUS * libm::sinf(angle);
            let side = RADIUS * (1. - libm::cosf(angle));
            x += dx * forward + dy * side;
            y += dy * forward - dx * side;
            if left <= BEND {
                heading -= angle;
                let shape = Kind::Car.chassis();
                steering = -libm::atan2f(shape.axles, RADIUS) / shape.lock;
                break;
            }
            left -= BEND;
        }
        for _ in 0..self.quarter {
            (x, y) = (-y, x);
            heading += FRAC_PI_2;
        }
        ([x, y], heading, steering)
    }
}

impl Taxi {
    pub fn speed(self) -> f32 {
        f32::from(self.motion & 127) * 0.1
    }

    pub(super) fn bytes(self) -> [u8; 5] {
        let [a, b] = self.along.to_le_bytes();
        [self.line, a, b, self.motion, self.dwell]
    }

    pub(super) fn read(bytes: &[u8]) -> Option<Self> {
        let [line, a, b, motion, dwell] = *bytes else {
            return None;
        };
        let along = u16::from_le_bytes([a, b]);
        ((1..=16).contains(&line)
            && motion & 127 <= 64
            && f32::from(along) <= Circuit::new(line).length() * 100. + 0.5)
            .then_some(Self {
                line,
                along,
                motion,
                dwell,
            })
    }

    fn distance(self) -> f32 {
        f32::from(self.along) * 0.01
    }

    fn pose(self, car: Vehicle) -> Vehicle {
        let ([x, y], heading, steering) = Circuit::new(self.line).sample(self.distance());
        let mut drive = Drive::new(car.drive.id(), heading, steering);
        if self.motion & 128 != 0 {
            drive.0 |= 1 << 29;
        } else if self.motion != 0 {
            drive.0 |= 1 << 30;
        }
        Vehicle {
            x,
            y,
            drive,
            taxi: Some(self),
            ..car
        }
    }

    pub(super) fn restore(self, v: Vehicle) -> Option<Vehicle> {
        if v.drive.kind() != Some(Kind::Car) || v.locals & Seat::DRIVER.mask() == 0 {
            return None;
        }
        let pose = self.pose(v);
        (pose.same_spot(v) && pose.drive.yaw() == v.drive.yaw()).then_some(pose)
    }

    fn ahead(self, metres: f32) -> Self {
        let d = (self.distance() + metres).rem_euclid(Circuit::new(self.line).length());
        Self {
            along: (d * 100.).round() as u16,
            ..self
        }
    }

    fn next(self, car: Vehicle, walkers: &[Walker], motors: &[Vehicle], hold: bool) -> Self {
        if self.dwell > 0 {
            return Self {
                dwell: self.dwell - 1,
                ..self
            };
        }
        let stopped = |dwell| Self {
            motion: 128,
            dwell,
            ..self
        };
        if hold {
            return stopped(3);
        }
        let path = Circuit::new(self.line);
        let mut target = 5.8_f32;
        let speed = self.speed();
        let stops = path
            .stops()
            .map(|s| (s - self.distance()).rem_euclid(path.length()));
        let stop = stops
            .into_iter()
            .filter(|d| *d > 0.005)
            .fold(f32::INFINITY, f32::min);
        let mut clear = stop;
        // Look at the swept lane, including the turn, rather than a ray
        // through the bonnet. A walker who is about to enter has priority.
        let horizon = 1.65 + speed * speed / 7.2;
        for i in 0..=(horizon / 0.5).ceil() as usize {
            let ahead = i as f32 * 0.5;
            let pose = self.ahead(ahead).pose(car);
            if pose.drive.steer().abs() > 0.1 {
                target = target.min((3.25_f32.powi(2) + 5.8 * ahead).sqrt());
            }
            let time = (ahead / speed.max(1.8)).min(1.25);
            if motors.iter().any(|&other| pose.overlaps(other))
                || walkers.iter().any(|w| {
                    let [x, y] = w.at;
                    let [vx, vy] = w.velocity;
                    pose.nearest(x, y) < 0.54 || pose.nearest(x + vx * time, y + vy * time) < 0.62
                })
            {
                clear = clear.min((ahead - 0.78).max(0.));
                break;
            }
        }
        if clear <= 0.005 {
            return stopped(2);
        }
        target = target.min((6.6 * clear).sqrt());
        let next = target.min(speed + 0.23).max(speed - 0.45);
        let metres = ((speed + next) * 0.05).min(clear);
        let mut taxi = self.ahead(metres);
        if stop <= metres + 0.005 {
            taxi.motion = 128;
            taxi.dwell = if stops[0] <= stops[1] { 36 } else { 52 };
        } else {
            taxi.motion = (next * 10.).round() as u8 | if target + 0.08 < speed { 128 } else { 0 };
        }
        taxi
    }
}

impl Vehicle {
    /// Add a driver's occupied lane for a cab deciding whether to pull out.
    pub fn approach(self, [vx, vy]: [f32; 2], cab: Vehicle, lanes: &mut Vec<Vehicle>) {
        lanes.push(self);
        let speed = vx.hypot(vy);
        if speed <= 1.8 {
            return;
        }
        // Don't start a turn if another driver would reach it before
        // we could finish. Once in their lane, clear it instead of
        // parking on the crossing. Always respect their actual position.
        let occupied = lanes.len();
        let count = ((speed * 3.6).min(52.) / 1.25).ceil() as u32;
        for step in 1..=count {
            let seconds = step as f32 * 1.25 / speed;
            let ahead = Self {
                x: self.x + vx * seconds,
                y: self.y + vy * seconds,
                ..self
            };
            if cab.overlaps(ahead) {
                lanes.truncate(occupied);
                break;
            }
            lanes.push(ahead);
        }
    }

    pub fn road_velocity(self) -> [f32; 2] {
        let speed = self.taxi.map_or(0., Taxi::speed);
        self.drive.axis().map(|v| speed * v)
    }

    pub(in crate::mobpit) fn end_service(&mut self) {
        if self.taxi.take().is_some() {
            self.drive = Drive::new(self.drive.id(), self.drive.yaw(), 0.);
        }
    }
}

impl RoomMovement {
    /// Survey once on the authority. Never spawn a car in an occupied bay,
    /// or use a loop whose corner cuts a building or a utility pole.
    pub fn start_taxi(&mut self) -> bool {
        let c = self.context;
        let Some(local) = city::block(c.seed, (c.x, c.y)) else {
            return false;
        };
        let base = ((local.1 + 2) * 5 + local.0 + 2) as u8 * PER_BLOCK;
        let id = base + PER_BLOCK;
        if self
            .parking
            .0
            .iter()
            .any(|v| v.drive.id() == id || v.taxi.is_some())
        {
            return false;
        }
        let key = grid::mix(c.seed, 0x57a1, c.x, c.y);
        let car = Vehicle {
            locals: Seat::DRIVER.mask()
                | if key & 4 != 0 {
                    Seat::REAR_RIGHT.mask()
                } else {
                    0
                },
            drive: Drive::new(id, 0., 0.),
            dents: 0,
            x: 0.,
            y: 0.,
            z: 0.,
            taxi: None,
        };
        // Keep the northbound car and east loading bay at the market
        // clear. Other blocks try the longer through streets first.
        let market = local == (0, 0);
        for i in 0..16_u8 {
            let turn = (i + key as u8 % 4) % 4;
            let line = 1 + turn + ((i ^ 4) & 12);
            if market && line != 1 {
                continue;
            }
            let route = Circuit::new(line);
            let mut taxi = Taxi {
                line,
                along: 0,
                motion: 128,
                dwell: 0,
            };
            let count = (route.length() / 0.32).ceil() as usize;
            let passes = (0..count).all(|index| {
                let pose = taxi.ahead(index as f32 * 0.32).pose(car);
                self.road_contact(pose, pose, Kind::Car.chassis(), None)
                    .is_none()
            });
            if !passes {
                continue;
            }
            if market {
                taxi.along = (route.stops()[0] * 100.).round() as u16;
                taxi.dwell = 56;
            } else {
                taxi = taxi.ahead(grid::unit(key) * route.length());
            }
            self.parking.0.push(taxi.pose(car));
            self.refresh_vehicles();
            return true;
        }
        false
    }

    /// Ten updates per second. The visible body blends these poses. The
    /// room and prediction use the same actual footprint for interaction.
    pub fn run_taxi(&mut self, walkers: &[Walker], motors: &[Vehicle], boarding: bool) -> bool {
        let Some(index) = self.parking.0.iter().position(|v| v.taxi.is_some()) else {
            return false;
        };
        let car = self.parking.0[index];
        let Some(taxi) = car.taxi else { return false };
        let next = taxi.next(car, walkers, motors, boarding);
        let mut v = next.pose(car);
        if next.along == taxi.along {
            self.parking.0[index] = v;
            return false;
        }
        let blocked = self
            .road_contact(car, v, Kind::Car.chassis(), Some(Obstacle::Parked(car)))
            .is_some()
            || self.excavation.disturbed(v.x, v.y);
        if blocked {
            v = Taxi {
                motion: 128,
                dwell: 4,
                ..taxi
            }
            .pose(car);
        }
        self.parking.0[index] = v;
        if blocked {
            return false;
        }
        self.refresh_vehicles();
        true
    }

    pub(super) fn refresh_vehicles(&mut self) {
        self.install_loose();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::DEFAULT_SEED;

    fn block(x: i32, y: i32) -> RoomMovement {
        RoomMovement::new(PitRoomContext {
            x: 20 + x,
            y: -60 + y,
            seed: DEFAULT_SEED,
        })
    }

    fn cab(room: &RoomMovement) -> Vehicle {
        room.parking
            .0
            .iter()
            .copied()
            .find(|v| v.taxi.is_some())
            .expect("active cab")
    }

    #[test]
    fn taxi_circuits_fit_among_the_seeded_shops_and_stop_twice_a_lap() {
        let mut routes = 0;
        for i in -2..=2 {
            for j in -2..=2 {
                let mut room = block(i, j);
                if !room.start_taxi() {
                    assert_ne!((i, j), (0, 0), "market pickup unavailable");
                    continue;
                }
                assert!(!room.start_taxi());
                routes += 1;
                let mut prev = cab(&room);
                let mut pickups = 0;
                let mut driven = 0.;
                for _ in 0..620 {
                    room.run_taxi(&[], &[], false);
                    let next = cab(&room);
                    assert!(next.x.abs().max(next.y.abs()) < 19.);
                    let distance = (prev.x - next.x).hypot(prev.y - next.y);
                    assert!(distance < 0.62, "teleport {prev:?} to {next:?}");
                    driven += distance;
                    if next.taxi.unwrap().dwell > 15 && prev.taxi.unwrap().dwell == 0 {
                        pickups += 1;
                    }
                    if next.taxi.unwrap().speed() > 0. {
                        assert!(!next.reachable(PitState {
                            x: next.x,
                            y: next.y,
                            ..PitState::default()
                        }));
                    }
                    let bytes = room.parking.pack();
                    assert_eq!(
                        Parking::read(&room.context, &bytes).pack(),
                        bytes,
                        "lost route at {i} {j} {next:?}"
                    );
                    prev = next;
                }
                assert!(
                    pickups >= 2 && driven > 58.,
                    "stuck at {i} {j} {prev:?} after {driven} m, {pickups} stops"
                );
            }
        }
        assert!(routes >= 8);
    }

    #[test]
    fn turning_across_the_market_road_leaves_the_through_lane_clear() {
        let mut room = block(0, 1);
        assert!(room.start_taxi());
        let start = cab(&room);
        let mut route = start.taxi.unwrap();
        let mut lanes = Vec::new();
        // The red car drives north and returns in reverse. Vary the
        // time of arrival across the cab's whole circuit.
        for vy in [-4.7_f32, 14.9] {
            let mut accidents = vec![];
            for phase in 0..320 {
                for _ in 0..2 {
                    route = route.next(start, &[], &[], false);
                }
                let mut cab = route.pose(start);
                let mut car = Vehicle {
                    drive: Drive::new(121, FRAC_PI_2, 0.),
                    taxi: None,
                    locals: 0,
                    x: 2.06,
                    y: -(20. + 2.4 * vy.abs()).copysign(vy),
                    ..start
                };
                while car.y * vy.signum() <= 20. {
                    lanes.clear();
                    car.approach([0., vy], cab, &mut lanes);
                    let next = cab.taxi.unwrap().next(cab, &[], &lanes, false).pose(cab);
                    if car.overlaps(cab) || car.overlaps(next) {
                        accidents.push((phase, car.y, cab.x, cab.y));
                        break;
                    }
                    cab = next;
                    car.y += 0.1 * vy;
                }
            }
            assert!(
                accidents.is_empty(),
                "speed {vy} collisions {} first {:?}",
                accidents.len(),
                accidents.first()
            );
        }
    }

    #[test]
    fn a_turning_taxi_and_a_walker_do_not_wait_for_one_another_forever() {
        use crate::mobpit::street::crowd::{population, Traffic};
        let mut room = block(0, 0);
        assert!(room.start_taxi());
        let motors: Vec<_> = room
            .parking
            .0
            .iter()
            .copied()
            .filter(|v| v.taxi.is_none())
            .collect();
        // Phase the full market crowd so people reach the front, side
        // and tail of the cab during the turn on different laps.
        for offset in [0, 1, 18, 20, 21, 23, 27] {
            let mut people = population(&PitRoomContext {
                x: 20,
                y: -60,
                seed: DEFAULT_SEED,
            });
            let mut car = cab(&room);
            let mut stops = 0;
            let mut waiting = 0;
            for tick in 1..=1650 {
                let traffic: Vec<_> = motors
                    .iter()
                    .chain([&car])
                    .map(|&v| {
                        let [vx, vy] = v.road_velocity();
                        Traffic::new(v, vx, vy)
                    })
                    .collect();
                let now = 1_798_792_300.0 + 3.37 * f64::from(offset) + f64::from(tick) / 30.;
                let walkers: Vec<_> = people
                    .iter_mut()
                    .map(|person| {
                        let w = person.walk(now, &traffic);
                        Walker {
                            at: [w.x, w.y],
                            velocity: [w.vx, w.vy],
                        }
                    })
                    .collect();
                if tick % 3 != 0 {
                    continue;
                }
                let taxi = car.taxi.unwrap();
                let next = taxi.next(car, &walkers, &motors, false);
                if next.dwell > 20 && taxi.dwell == 0 {
                    stops += 1;
                }
                waiting = if next.along == taxi.along {
                    waiting + 1
                } else {
                    0
                };
                assert!(
                    waiting < 100,
                    "cab stuck at {taxi:?}, clock offset {offset}"
                );
                car = next.pose(car);
            }
            assert!(stops >= 3, "only {stops} stops, clock offset {offset}");
        }
    }

    #[test]
    fn taxi_yields_to_a_pedestrian_and_keeps_the_door_clear() {
        let mut room = block(0, 0);
        assert!(room.start_taxi());
        let start = cab(&room);
        let at = [-4.73, -1.02];
        for _ in 0..80 {
            room.run_taxi(
                &[Walker {
                    at,
                    velocity: [0., 0.],
                }],
                &[],
                false,
            );
        }
        let waiting = cab(&room);
        assert!(waiting.same_spot(start));
        assert!(waiting.drive.braking());
        for _ in 0..20 {
            room.run_taxi(&[], &[], true);
        }
        assert!(cab(&room).same_spot(start));
        for _ in 0..20 {
            room.run_taxi(&[], &[], false);
        }
        let moving = cab(&room);
        assert!(moving.taxi.unwrap().speed() > 1.5);
        assert!(moving.x > start.x + 1.);
        let bytes = room.parking.pack();
        let mut restored = block(0, 0);
        restored.restore_parking(&bytes);
        assert_eq!(moving, cab(&restored));
        for _ in 0..25 {
            room.run_taxi(&[], &[], false);
            restored.run_taxi(&[], &[], false);
            assert_eq!(cab(&room), cab(&restored));
        }
    }

    #[test]
    fn an_evicted_taxi_driver_never_reclaims_the_car() {
        let mut room = block(0, 0);
        assert!(room.start_taxi());
        let v = cab(&room);
        assert!(room.unseat(v, Seat::DRIVER));
        let bytes = room.parking.pack();
        room.restore_parking(&bytes);
        assert!(!room.run_taxi(&[], &[], false));
        assert!(room
            .parking
            .0
            .iter()
            .any(|w| w.same_spot(v) && w.taxi.is_none()));
    }
}
