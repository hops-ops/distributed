//! Project the street in listener space. Both renderers use the contact
//! time and coordinates from the authoritative room, so snapshot repeats
//! and camera changes can't trigger another impact.
use super::*;
use game_sim::mobpit::street::{Fitting, Panels, FITTINGS};

#[derive(Clone, Copy)]
struct Source<const N: usize> {
    row: [f32; N],
    offset: Vector3,
}

impl<const N: usize> Default for Source<N> {
    fn default() -> Self {
        Self {
            row: [0.; N],
            offset: Vector3::ZERO,
        }
    }
}
impl<const N: usize> Source<N> {
    fn pan(self, right: Vector3) -> f32 {
        right.dot(self.offset.normalize_or_zero()) as f32
    }
}

#[derive(Default)]
pub(super) struct Acoustics {
    rolling: [Source<{ sound::ROAD_WIDTH }>; sound::ROAD_SLOTS],
    hits: [Source<{ sound::IMPACT_WIDTH }>; sound::IMPACT_SLOTS],
}

impl Acoustics {
    pub(super) fn motors(&mut self, frames: &[Frame], models: &HashMap<Key, Model>, eye: Vector3) {
        for (slot, f) in self
            .rolling
            .iter_mut()
            .zip(frames.iter().filter(|f| f.driver))
        {
            let Some(kind) = f.drive.kind() else { continue };
            let code = match kind {
                Kind::Car => sound::CAR,
                Kind::Truck => sound::TRUCK,
                Kind::Motorcycle => sound::MOTORCYCLE,
                Kind::Moped => sound::MOPED,
                Kind::Bicycle => sound::BICYCLE,
                Kind::Skateboard => sound::BOARD,
                Kind::Skates => sound::SKATES,
            };
            let [dx, dy] = f.drive.axis();
            let side = (dy * f.vx - dx * f.vy).abs();
            let slip = if f.drive.skid() {
                if f.drive.braking() {
                    1.
                } else {
                    0.63
                }
            } else {
                0.
            };
            let spin = models.get(&f.key).map_or(0., |m| m.pose.burnout.abs());
            slot.offset = if f.mine { Vector3::ZERO } else { f.at - eye };
            slot.row = [
                f.drive.id() as f32,
                code as f32,
                dx * f.vx + dy * f.vy,
                f.throttle.abs(),
                f32::from(f.drive.braking()),
                ((side - 0.57) / 3.6).clamp(slip, 1.),
                slot.offset.length() as f32,
                0.,
                f32::from(f.loose),
                spin,
                Panels(f.dents).engine(),
                f.depth,
            ];
        }
    }

    pub(super) fn hit(&mut self, hit: incident::Incident, block: (i32, i32), offset: Vector3) {
        let distance = offset.length() as f32;
        if distance > 39. {
            return;
        }
        let kind = match hit.kind {
            incident::METAL => sound::PANEL,
            incident::STONE => sound::WALL,
            incident::DOOR => sound::WOOD,
            k if k >= incident::FIXTURE => match FITTINGS
                .get(usize::from(k - incident::FIXTURE))
                .map(|v| v.0)
            {
                Some(Fitting::Utility) => sound::WOOD,
                Some(Fitting::Hydrant) => sound::PIPE,
                Some(Fitting::Bin) => sound::PANEL,
                _ => sound::POST,
            },
            _ => sound::BODY,
        };
        let id = [
            block.0 as u32,
            block.1 as u32,
            u32::from(hit.kind),
            hit.at[0].to_bits(),
            hit.at[1].to_bits(),
        ]
        .into_iter()
        .fold(u32::from(hit.stamp()), |a, b| {
            (a.rotate_left(7) ^ b).wrapping_mul(0x9e37_79b9)
        });
        self.add(id, kind, hit.speed, offset);
    }

    pub(super) fn door(&mut self, cue: props::DoorSound, offset: Vector3) {
        if offset.length_squared() < 14. * 14. {
            let kind = if cue.opening {
                sound::HINGE
            } else {
                sound::LATCH
            };
            self.add(cue.id, kind, 1.38, offset);
        }
    }

    pub(super) fn car_door(&mut self, id: u32, opening: bool, offset: Vector3) {
        if offset.length_squared() < 17. * 17. {
            self.add(
                id,
                if opening { sound::HANDLE } else { sound::SLAM },
                if opening { 1.9 } else { 3.4 },
                offset,
            );
        }
    }

    fn add(&mut self, id: u32, kind: u8, speed: f32, offset: Vector3) {
        let mut candidate = Source {
            row: [
                ((id >> 8) | 1) as f32,
                f32::from(kind),
                speed,
                offset.length() as f32,
                0.,
            ],
            offset,
        };
        let weight = |source: &Source<5>| source.row[2] / (1. + 0.17 * source.row[3]);
        for h in &mut self.hits {
            if weight(&candidate) > weight(h) {
                std::mem::swap(h, &mut candidate);
            }
        }
    }

    pub(super) fn write(&self, right: Vector3, packet: &mut [f32]) {
        for (src, dst) in self.rolling.iter().zip(
            packet[sound::ROAD_START..sound::IMPACT_START]
                .as_chunks_mut::<{ sound::ROAD_WIDTH }>()
                .0,
        ) {
            *dst = src.row;
            dst[7] = src.pan(right);
        }
        for (src, dst) in self.hits.iter().zip(
            packet[sound::IMPACT_START..]
                .as_chunks_mut::<{ sound::IMPACT_WIDTH }>()
                .0,
        ) {
            *dst = src.row;
            dst[4] = src.pan(right);
        }
    }
}
