//! A short history for late observers. A resident normally needs no
//! updates at all: both sides know their route and world-clock phase.
//! Transmit only the time lost waiting, and a single impulse per contact.
use super::{crowd::Person, length, PitState, Vehicle};

pub const RESIDENTS: u8 = 12;
pub const PERSON: u8 = 12;
pub const MOB: u8 = 13;
pub const METAL: u8 = 14;
pub const STONE: u8 = 15;
pub const FIXTURE: u8 = 16;
pub const DOOR: u8 = FIXTURE + super::FITTINGS.len() as u8;
pub const LIFE: f64 = 4.;
pub const REST: f64 = 2.35;
const SIZE: usize = 12;
const LIMIT: usize = 24;

/// For a pedestrian the vector is the displacement of the fall. For
/// other contacts it is the outward direction of debris and sparks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Incident {
    pub kind: u8,
    pub time: f64,
    pub at: [f32; 3],
    pub way: [f32; 2],
    pub speed: f32,
}

impl Incident {
    /// Time in hundredths of a second, modulo 655.36 s. The active
    /// history is much shorter than this even across a room handoff.
    pub fn stamp(self) -> u16 {
        (self.time * 100.).round() as u64 as u16
    }

    pub fn same(self, other: Self) -> bool {
        self.kind == other.kind && self.stamp() == other.stamp() && self.at == other.at
    }

    pub fn resident(self, i: usize) -> bool {
        self.kind < RESIDENTS && usize::from(self.kind) == i
    }

    pub fn age(self, now: f64) -> f32 {
        (now - self.time).max(0.) as f32
    }

    /// The fall has a short ballistic arc, a slide on the ground,
    /// a moment to recover, then a return to the walking route.
    pub fn tumble(self, now: f64, route: [f32; 2]) -> ([f32; 3], f32) {
        let age = self.age(now);
        let arc = (age / 0.57).clamp(0., 1.);
        let drift = (age / 0.90).clamp(0., 1.);
        let drift = drift * (2. - drift);
        let ease = |x: f32| {
            let t = x.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let back = ease((age - REST as f32) / (LIFE - REST) as f32);
        let rotation = ease(age / 0.42) * (1. - ease((age - 1.22) / 1.08));
        let xy = |i: usize| (self.at[i] + drift * self.way[i]) * (1. - back) + route[i] * back;
        let z = self.at[2] + arc * (1. - arc) * (self.speed * 0.17).min(2.15);
        ([xy(0), xy(1), z], rotation)
    }
}

pub fn pack(people: &[Person], incidents: &[Incident]) -> Vec<u8> {
    let delay = |p: &Person| (p.delay() * 24.).round() as i16;
    let len = people
        .iter()
        .take(usize::from(RESIDENTS))
        .rposition(|p| delay(p) != 0)
        .map_or(0, |i| i + 1);
    if len == 0 && incidents.is_empty() {
        return vec![];
    }
    let mut out = Vec::with_capacity(1 + len * 2 + incidents.len().min(LIMIT) * SIZE);
    out.push(len as u8);
    for p in &people[..len] {
        out.extend_from_slice(&delay(p).to_le_bytes());
    }
    for impact in &incidents[incidents.len().saturating_sub(LIMIT)..] {
        out.push(impact.kind);
        out.extend_from_slice(&impact.stamp().to_le_bytes());
        for v in impact.at {
            out.extend_from_slice(&((v * 500.).round() as i16).to_le_bytes());
        }
        for v in impact.way {
            out.push((v * 36.).round() as i8 as u8);
        }
        out.push((impact.speed * 10.).round() as u8);
    }
    out
}

pub fn observe(data: &[u8], people: &mut [Person], now: f64) -> Vec<Incident> {
    let count = usize::from(data.first().copied().unwrap_or(0));
    if count > usize::from(RESIDENTS) || (count > 0 && data.len() < 1 + count * 2) {
        return vec![];
    }
    for (i, p) in people.iter_mut().enumerate() {
        let delay = if i < count {
            i16::from_le_bytes([data[1 + 2 * i], data[2 + 2 * i]])
        } else {
            0
        };
        p.sync(f64::from(delay) / 24., now);
    }
    let tick = (now * 100.).round() as u64 as u16;
    data.get(1 + count * 2..)
        .unwrap_or_default()
        .as_chunks::<SIZE>()
        .0
        .iter()
        .take(LIMIT)
        .filter_map(|row| {
            let age =
                f64::from(tick.wrapping_sub(u16::from_le_bytes([row[1], row[2]])) as i16) / 100.;
            if !(-2.0..=LIFE).contains(&age) {
                return None;
            }
            let coord = |k: usize| f32::from(i16::from_le_bytes([row[k], row[k + 1]])) * 0.002;
            Some(Incident {
                kind: row[0],
                time: (now * 100.).round() / 100. - age,
                at: [coord(3), coord(5), coord(7)],
                way: [row[9], row[10]].map(|v| f32::from(v as i8) / 36.),
                speed: f32::from(row[11]) * 0.1,
            })
        })
        .collect()
}

/// Both feet and wheels must share an elevation. Test the middle of the
/// sweep too: small wheels can move more than their radius in one input.
pub fn hits(start: PitState, end: PitState, at: [f32; 3], radius: f32, height: f32) -> bool {
    let (Some(v), Some(w)) = (Vehicle::of(start), Vehicle::of(end)) else {
        return false;
    };
    let s = v.drive.kind().unwrap().chassis();
    let [x, y, z] = at;
    if v.z > z + height
        || v.z + s.height.max(0.52) < z
        || (v.x - x).abs().max((v.y - y).abs()) > s.half + radius + 0.75
    {
        return false;
    }
    let d0 = v.nearest(x, y);
    let middle = Vehicle {
        x: 0.5 * (v.x + w.x),
        y: 0.5 * (v.y + w.y),
        ..w
    };
    let d1 = w.nearest(x, y).min(middle.nearest(x, y));
    if d1 > radius || d1 > d0 + 0.001 {
        return false;
    }
    let dx = w.x - v.x;
    let dy = w.y - v.y;
    length(dx, dy) > 0.0001 && (x - v.x) * dx + (y - v.y) * dy >= -0.03
}

#[cfg(test)]
mod tests {
    use super::super::{crowd, Drive};
    use super::*;
    use crate::mobpit::{PitRoomContext, DEFAULT_SEED};

    #[test]
    fn the_bumper_hits_people_beside_it_only_on_the_same_level() {
        let v = PitState {
            drive: Drive::new(121, 0., 0.).0,
            vx: 14.,
            ..Default::default()
        };
        let w = PitState { x: 0.46, ..v };
        for (at, touched) in [
            ([2.7, 0.3, 0.], true),
            ([2.7, 0.3, 3.1], false),
            ([2.7, 1.55, 0.], false),
            ([-2.22, 0., 0.], false),
        ] {
            assert_eq!(hits(v, w, at, 0.33, 1.72), touched);
        }
        assert!(hits(
            PitState { vx: -5., ..v },
            PitState { x: -0.15, ..v },
            [-2.4, 0., 0.],
            0.33,
            1.72
        ));
    }

    #[test]
    fn a_late_observer_recovers_the_same_fall_across_clock_wraparound() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let mut crowd = crowd::population(&ctx);
        let now = 655.42;
        let hit = Incident {
            kind: 2,
            time: 655.34,
            at: [2., -3., 0.],
            way: [1., -2.],
            speed: 9.,
        };
        let mut authority = crowd.clone();
        authority[2].sync(0.5, now);
        let data = pack(&authority, &[hit]);
        let received = observe(&data, &mut crowd, now);
        assert_eq!(received.len(), 1);
        assert_eq!(crowd[2].delay(), 0.5);
        assert!((received[0].time - hit.time).abs() < 0.0001);
        let route = [2.1, -2.76];
        let (at, rotation) = received[0].tumble(hit.time + 0.47, route);
        assert!(rotation > 0.98 && at[2] > 0.1 && at[1] < -4.);
        assert_eq!(
            received[0].tumble(hit.time + LIFE, route),
            ([route[0], route[1], 0.], 0.)
        );
        assert_eq!(pack(&crowd::population(&ctx), &[]), Vec::<u8>::new());
        for i in 0..data.len() {
            assert!(observe(&data[..i], &mut crowd, now).is_empty());
        }
    }
}
