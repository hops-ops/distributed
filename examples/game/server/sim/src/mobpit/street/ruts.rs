//! Two shallow grooves per axle on soft ground. Stored separately from
//! the voxel depths so driving never forces a terrain or shoreline rebuild.
//! Each block owns at most 576 bytes of compressed wheel contacts.
use super::*;

const LIMIT: usize = 32;
const CENTIMETRES: f32 = 100.;
const MAX_CHORD: f32 = 2.18;
const EDGE: f32 = HALF + crate::mobpit::PASSAGE;
const STRIDE: usize = 18;
type Axle = [[i16; 2]; 2];

impl Kind {
    pub fn half_track(self) -> f32 {
        match self {
            Self::Car => 0.772,
            Self::Truck => 0.808,
            _ => 0.,
        }
    }

    pub fn tread_mm(self) -> u8 {
        match self {
            Self::Truck => 144,
            Self::Car => 113,
            Self::Bicycle => 34,
            Self::Motorcycle | Self::Moped => 78,
            Self::Skateboard | Self::Skates => 38,
        }
    }
}

fn axle(v: Vehicle, kind: Kind, front: bool) -> [[f32; 2]; 2] {
    let d = kind.chassis().axles * if front { 0.5 } else { -0.5 };
    let left = kind.half_track();
    [v.point(d, left), v.point(d, -left)]
}

fn quantize(at: [[f32; 2]; 2]) -> Axle {
    at.map(|p| p.map(|m| (m * CENTIMETRES).round() as i16))
}

fn distance2([x, y]: [f32; 2], [ax, ay, bx, by]: [f32; 4]) -> f32 {
    let (u, w) = (bx - ax, by - ay);
    let (dx, dy) = (x - ax, y - ay);
    let along = ((dx * u + dy * w) / (u * u + w * w).max(0.00001)).clamp(0., 1.);
    (dx - along * u).powi(2) + (dy - along * w).powi(2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rut {
    from: Axle,
    to: Axle,
    pub width_mm: u8,
    pub depth_mm: u8,
}

impl Rut {
    /// One segment per wheel, in local metres. Single-track vehicles have
    /// identical segments. Taking the deepest impression never adds them.
    pub fn strips(&self) -> [[f32; 4]; 2] {
        std::array::from_fn(|i| {
            let [ax, ay] = self.from[i];
            let [bx, by] = self.to[i];
            [ax, ay, bx, by].map(|c| f32::from(c) / CENTIMETRES)
        })
    }

    fn valid(&self) -> bool {
        self.from != self.to
            && (30..=150).contains(&self.width_mm)
            && (1..=60).contains(&self.depth_mm)
            && [self.from, self.to].iter().all(|a| {
                let [[x, y], [u, w]] = *a;
                a.iter()
                    .flatten()
                    .all(|c| f32::from(*c).abs() <= EDGE * CENTIMETRES)
                    && (f32::from(x) - f32::from(u)).hypot(f32::from(y) - f32::from(w)) <= 165.
            })
            && self
                .strips()
                .iter()
                .all(|&[x, y, u, w]| (x - u).hypot(y - w) <= MAX_CHORD)
    }

    fn extend(&mut self, next: Self) -> bool {
        if self.to != next.from || self.width_mm != next.width_mm || self.depth_mm != next.depth_mm
        {
            return false;
        }
        let joined = Self {
            to: next.to,
            ..*self
        };
        if !joined.valid() {
            return false;
        }
        for (line, [x, y]) in joined.strips().into_iter().zip(self.to) {
            let mid = [x, y].map(|v| f32::from(v) / CENTIMETRES);
            let [ax, ay, bx, by] = line;
            let [x, y] = mid;
            if (x - ax) * (bx - x) + (y - ay) * (by - y) < 0.
                || distance2(mid, line) > 0.035 * 0.035
            {
                return false;
            }
        }
        *self = joined;
        true
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ruts(Vec<Rut>);

impl Ruts {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn newest(&self) -> impl Iterator<Item = &Rut> {
        self.0.iter().rev()
    }

    fn press(&mut self, segment: Rut) -> bool {
        if !segment.valid() {
            return false;
        }
        // Other drivers may have put down a track in the same tick.
        for i in (self.0.len().saturating_sub(8)..self.0.len()).rev() {
            if self.0[i].extend(segment) {
                self.0[i..].rotate_left(1);
                return true;
            }
        }
        if self.0.len() == LIMIT {
            self.0.remove(0);
        }
        self.0.push(segment);
        true
    }

    /// Smooth shoulders. Repeated passes deepen a track only to the
    /// pressure of the heaviest tyre, even after driving back and forth.
    pub fn depth(&self, x: f32, y: f32) -> f32 {
        let mut deepest = 0_f32;
        for rut in &self.0 {
            let [a, b] = rut.from[0];
            if (x - f32::from(a) * 0.01).abs() > 4.1 || (y - f32::from(b) * 0.01).abs() > 4.1 {
                continue;
            }
            let width = f32::from(rut.width_mm) * 0.001;
            for line in rut.strips() {
                let r = distance2([x, y], line) / (width * width);
                if r < 1. {
                    let bed = 1. - r * r * (3. - 2. * r);
                    deepest = deepest.max(0.001 * f32::from(rut.depth_mm) * bed);
                }
            }
        }
        deepest
    }

    pub(in crate::mobpit) fn support(&self, v: Vehicle) -> f32 {
        let Some(kind) = v.drive.kind().filter(|_| !self.is_empty()) else {
            return 0.;
        };
        let mut sum = 0.;
        for front in [true, false] {
            for [x, y] in axle(v, kind, front) {
                sum += self.depth(x, y);
            }
        }
        sum * 0.25
    }

    pub(in crate::mobpit) fn clear_under(&mut self, p: [f32; 2], radius: f32) {
        self.0.retain(|rut| {
            rut.strips()
                .iter()
                .all(|line| distance2(p, *line) > radius * radius)
        });
    }

    // 0xffff can never identify a terrain post. Omit the entire prefix
    // in rooms without wheel tracks, including every legacy snapshot.
    pub(in crate::mobpit) fn pack(&self, bytes: &mut Vec<u8>) {
        if self.is_empty() {
            return;
        }
        bytes.extend([255, 255, self.0.len() as u8]);
        for rut in &self.0 {
            for n in [rut.from, rut.to].into_iter().flatten().flatten() {
                bytes.extend(n.to_le_bytes());
            }
            bytes.extend([rut.width_mm, rut.depth_mm]);
        }
    }

    pub(in crate::mobpit) fn read(bytes: &mut &[u8]) -> Option<Self> {
        let [255, 255, count, tail @ ..] = *bytes else {
            return Some(Self::default());
        };
        let n = usize::from(*count);
        if !(1..=LIMIT).contains(&n) {
            return None;
        }
        let (payload, rest) = tail.split_at_checked(n * STRIDE)?;
        let mut out = Vec::with_capacity(n);
        for row in payload.as_chunks::<STRIDE>().0 {
            let read = |i: usize| i16::from_le_bytes([row[i], row[i + 1]]);
            let axle = |i| [[read(i), read(i + 2)], [read(i + 4), read(i + 6)]];
            let rut = Rut {
                from: axle(0),
                to: axle(8),
                width_mm: row[16],
                depth_mm: row[17],
            };
            if !rut.valid() {
                return None;
            }
            out.push(rut);
        }
        *bytes = rest;
        Some(Self(out))
    }
}

impl RoomMovement {
    /// Apply one consumed driving step on the authority. Neither spectators
    /// nor the passenger rows generate their own divergent trail.
    pub fn press_wheels(&mut self, start: PitState, end: PitState) -> bool {
        if start.dash != 0
            || end.dash != 0
            || !start.grounded()
            || !end.grounded()
            || (start.x == end.x && start.y == end.y)
        {
            return false;
        }
        let (Some(a), Some(b)) = (Vehicle::of(start), Vehicle::of(end)) else {
            return false;
        };
        if a.drive.id() != b.drive.id() {
            return false;
        }
        let water = living::WaterContact::decode(end.ambient);
        if !self.road_surface(b, 0., water).loose {
            return false;
        }
        let kind = b.drive.kind().unwrap();
        let load = match kind {
            Kind::Truck => 32,
            Kind::Car => 24,
            Kind::Motorcycle | Kind::Moped => 18,
            _ => 9,
        };
        self.excavation.ruts.press(Rut {
            from: quantize(axle(a, kind, false)),
            to: quantize(axle(b, kind, false)),
            width_mm: kind.tread_mm(),
            depth_mm: if b.drive.skid() {
                load + load * 3 / 4
            } else {
                load
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::{earth::Excavation, DEFAULT_SEED};

    fn line(x: i16, end: i16, y: i16) -> Rut {
        Rut {
            from: [[x, y + 77], [x, y - 77]],
            to: [[end, y + 77], [end, y - 77]],
            width_mm: 113,
            depth_mm: 24,
        }
    }

    #[test]
    fn parallel_tracks_compress_across_interleaved_drivers_and_evict_the_oldest() {
        let mut ruts = Ruts::default();
        for x in (0..200).step_by(10) {
            for y in [0, 300] {
                assert!(ruts.press(line(x, x + 10, y)));
            }
        }
        assert_eq!(ruts.0.len(), 2);
        for y in [-0.77, 0.77, 2.23, 3.77] {
            assert!((ruts.depth(1., y) - 0.024).abs() < 0.0001);
        }
        assert_eq!(ruts.depth(1., 0.), 0.);
        assert!(ruts.press(line(200, 150, 300)));
        assert_eq!(ruts.0.len(), 3, "reversing never erases a track");
        for y in (500..1500).step_by(20) {
            ruts.press(line(0, 100, y));
        }
        assert_eq!(ruts.0.len(), LIMIT);
        assert_eq!(ruts.depth(1., 0.77), 0.);
        let mut bytes = Vec::new();
        ruts.pack(&mut bytes);
        assert_eq!(bytes.len(), 3 + STRIDE * LIMIT);
        assert_eq!(Ruts::read(&mut bytes.as_slice()), Some(ruts));
    }

    #[test]
    fn cuts_and_tracks_round_trip_independently_and_reject_invalid_geometry() {
        let mut bed = Excavation::default();
        assert!(bed.ruts.press(line(0, 120, 0)));
        assert!(bed.same_floor(&Excavation::default()));
        let bytes = bed.pack();
        assert_eq!(Excavation::unpack(&bytes), Some(bed.clone()));
        for i in 1..bytes.len() {
            assert!(Excavation::unpack(&bytes[..i]).is_none(), "prefix {i}");
        }
        for (i, byte) in [(2, 0), (2, 33), (4, 127), (12, 6), (19, 0), (20, 61)] {
            let mut invalid = bytes.clone();
            invalid[i] = byte;
            assert!(Excavation::unpack(&invalid).is_none(), "{invalid:?}");
        }
        let mut mixed = bytes.clone();
        let index = 3960u16.to_le_bytes();
        let post = [index[0], index[1], 1, 7];
        mixed.extend(post);
        let mut cut = Excavation::unpack(&mixed).unwrap();
        assert!(!bed.same_floor(&cut));
        assert_eq!(cut.pack(), mixed);
        cut.ruts.clear_under([0., 0.], 2.);
        assert_eq!(cut.pack(), post);
    }

    #[test]
    fn a_parked_truck_follows_a_blast_and_the_restored_ruts() {
        let mut room = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: 0,
        });
        let (x, y) = (7., 0.);
        let top = room.terrain().surface(x, y).unwrap().0;
        let truck = PitState {
            x,
            y,
            z: top,
            drive: Drive::new(122, 0., 0.).0,
            travel: living::LIFT | WHEELS,
            ..Default::default()
        };
        let v = Vehicle::of(truck).unwrap();
        let mut cuts = Excavation::default();
        for front in [false, true] {
            let points = axle(v, Kind::Truck, front);
            assert!(cuts.ruts.press(Rut {
                from: quantize(points.map(|[x, y]| [x - 0.5, y])),
                to: quantize(points.map(|[x, y]| [x + 0.5, y])),
                width_mm: Kind::Truck.tread_mm(),
                depth_mm: 32,
            }));
        }
        let z = top - cuts.ruts.support(v);
        assert!((top - z - 0.032).abs() < 0.001);
        room.set_cuts(cuts.clone());
        let mut parked = Parking::default();
        parked.put(PitState { z, ..truck }, 0);
        room.restore_parking(&parked.pack());
        assert!(room.excavate([x, y, top]));
        let bottom = room.terrain().surface(x, y).unwrap().0;
        assert!(bottom < top - 1.);
        assert!((room.parking().0[0].z - bottom).abs() < 0.001);
        room.set_cuts(cuts);
        assert!((room.parking().0[0].z - z).abs() < 0.001);
    }

    #[test]
    fn only_a_grounded_driver_on_soil_creates_physical_wheel_depressions() {
        let mut room = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: 20,
            y: -57,
        });
        let run = |x| {
            let y = -14.;
            let z = room
                .ground()
                .terrain()
                .unwrap()
                .height_at([x, y])
                .unwrap()
                .0;
            PitState {
                x,
                y,
                z,
                drive: Drive::new(121, 0., 0.).0,
                travel: living::LIFT | WHEELS,
                ..Default::default()
            }
        };
        let a = run(3.);
        let b = run(3.4);
        let mut city = RoomMovement::new(PitRoomContext {
            seed: DEFAULT_SEED,
            x: 20,
            y: -60,
        });
        assert!(!city.press_wheels(a, b));
        for bad in [
            PitState { air: 1, ..b },
            PitState {
                travel: b.travel | Seat::FRONT.bits(),
                ..b
            },
            PitState { z: -1.2, ..b },
            PitState { dash: 1, ..b },
            PitState { drive: 0, ..b },
            a,
        ] {
            assert!(!room.press_wheels(a, bad));
        }
        let free = room.road_step(b, PitInput::default()).unwrap().0;
        assert!(room.press_wheels(a, b), "{a:?} {b:?}");
        let rut = room.cuts().ruts.newest().next().unwrap();
        assert_eq!(rut.depth_mm, 24);
        let deep = PitState {
            drive: b.drive | 1 << 31,
            ..b
        };
        assert!(room.press_wheels(a, deep));
        let sunk = room.road_step(b, PitInput::default()).unwrap().0;
        assert!((free.z - sunk.z - 0.021).abs() < 0.002, "{free:?} {sunk:?}");
        let mut later = RoomMovement::new(room.context);
        later.set_cuts(Excavation::unpack(&room.cuts().pack()).unwrap());
        assert_eq!(later.road_step(b, PitInput::default()).unwrap().0, sunk);
        assert!(later.cuts().is_empty());
    }
}
