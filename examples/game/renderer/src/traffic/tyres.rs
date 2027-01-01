//! Steering, wheel spin and tread impressions. Keep both contact
//! points in world metres across a handoff and project them to the current
//! floating origin when packing the road shader. No extra draw calls.
use super::{Drive, Kind};
use std::collections::VecDeque;

const PAIRS: usize = 32;
pub(crate) const ROWS: usize = PAIRS * 3;
const SECONDS: f32 = 24.;

pub(crate) fn half_track(kind: Kind) -> f32 {
    kind.half_track()
}

/// A film of water lifts into spray. Snow also holds down dust and tyre
/// smoke but never throws liquid droplets on its own.
#[derive(Clone, Copy, Default)]
pub(crate) struct Surface {
    pub water: f32,
    pub dry: f32,
}

impl Surface {
    pub fn new(air: distributed_game_world::weather::Atmosphere) -> Self {
        let thaw = (1. - 6. * air.frost).max(0.);
        let water = air.wetness * thaw;
        Self {
            water: if water > 0.25 { water } else { 0. },
            dry: (1. - air.wetness * 4.).max(0.) * thaw,
        }
    }

    pub fn spray(self, speed: f32, sliding: bool) -> f32 {
        (speed - 1.5).max(0.) * if sliding { 0.15 } else { 0.096 } * self.water.sqrt()
    }
}

/// Both front wheel axes intersect the rear axle at the same instantaneous
/// centre of rotation (Ackermann steering). Ordered left, right for each axle.
#[derive(Clone, Copy, Default)]
pub(super) struct Wheels {
    pub angles: [f32; 2],
    pub spin: [f32; 4],
}

impl Wheels {
    pub fn advance(&mut self, kind: Kind, turn: f32, front: f32, rear: f32) {
        // The forward component of velocity measures distance at the middle
        // of the rear axle. The outside tyre covers a longer arc. The front
        // tyres also travel sideways as the nose swings round.
        let tangent = turn.tan();
        let offset = half_track(kind) * tangent / kind.chassis().axles;
        for (i, forward) in [1. - offset, 1. + offset].into_iter().enumerate() {
            self.angles[i] = tangent.atan2(forward);
            self.spin[i] = (self.spin[i] + front * forward.hypot(tangent)) % super::TAU;
            self.spin[i + 2] = (self.spin[i + 2] + rear * forward) % super::TAU;
        }
    }
}

#[derive(Clone, Copy)]
struct Axle {
    at: [f64; 2],
    side: [f64; 2],
}

impl Axle {
    fn contact(drive: Drive, kind: Kind, x: f64, z: f64, front: bool) -> Self {
        let [dx, dy] = drive.axis().map(f64::from);
        let rear = f64::from(kind.chassis().axles) * if front { -0.5 } else { 0.5 };
        let offset = f64::from(half_track(kind));
        Self {
            at: [x - rear * dx, z + rear * dy],
            side: [offset * dy, offset * dx],
        }
    }
}

struct Segment {
    start: Axle,
    end: Axle,
    age: f32,
    width: f32,
    strength: f32,
    life: f32,
}

/// Signed width distinguishes a cut through the soil from a rubber mark.
pub(crate) struct Contact {
    pub key: u64,
    pub drive: Drive,
    pub x: f64,
    pub z: f64,
    pub loose: bool,
    pub wet: bool,
    pub hand: bool,
}

struct WheelPath {
    key: u64,
    vehicle: u8,
    front: bool,
    loose: bool,
    wet: bool,
    start: Axle,
    last: Axle,
    seen: bool,
}

#[derive(Default)]
pub(crate) struct Marks {
    seed: Option<u32>,
    sliding: Vec<WheelPath>,
    recent: VecDeque<Segment>,
    soil: Vec<(f32, [[f32; 4]; 3])>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.sliding.is_empty() && self.recent.is_empty() && self.soil.is_empty()
    }
    pub fn update(&mut self, seed: u32, dt: f32, drivers: impl Iterator<Item = Contact>) {
        self.soil.clear();
        if self.seed.replace(seed) != Some(seed) {
            self.sliding.clear();
            self.recent.clear();
        }
        for line in &mut self.recent {
            line.age += dt;
        }
        self.recent.retain(|line| line.age < line.life);
        for path in &mut self.sliding {
            path.seen = false;
        }
        for Contact {
            key,
            drive,
            x,
            z,
            loose,
            wet,
            hand,
        } in drivers
        {
            if !loose && !wet && !drive.skid() {
                continue;
            }
            let Some(kind) = drive.kind() else { continue };
            let width = f32::from(kind.tread_mm()) * if loose { -0.001 } else { 0.001 };
            for front in [false, true] {
                // At cruising speed the rear tyres follow the front paths.
                // A turn or hard braking separates the four contact patches.
                if front
                    && (!kind.enclosed()
                        || hand
                        || !(drive.skid() && drive.braking()
                            || (loose || wet) && drive.steer().abs() > 0.2))
                {
                    continue;
                }
                let end = Axle::contact(drive, kind, x, z, front);
                let Some(path) = self.sliding.iter_mut().find(|path| {
                    path.key == key
                        && path.vehicle == drive.id()
                        && path.front == front
                        && path.loose == loose
                        && path.wet == wet
                }) else {
                    if self.sliding.len() < 96 {
                        self.sliding.push(WheelPath {
                            key,
                            vehicle: drive.id(),
                            front,
                            loose,
                            wet,
                            start: end,
                            last: end,
                            seen: true,
                        });
                    }
                    continue;
                };
                path.seen = true;
                let travel = (end.at[0] - path.last.at[0]).hypot(end.at[1] - path.last.at[1]);
                path.last = end;
                // Reject a discontinuity against the last observed sample,
                // independently of the longer accumulated mark segment.
                if dt > 0.25 || travel > f64::from((33. * dt + 0.2).clamp(0.5, 3.)) {
                    path.start = end;
                    continue;
                }
                let start = path.start;
                let length = (end.at[0] - start.at[0]).hypot(end.at[1] - start.at[1]);
                let turn = (end.side[0] - start.side[0]).hypot(end.side[1] - start.side[1]);
                if length < 0.24 || (turn < 0.035 && length < if loose { 0.85 } else { 0.42 }) {
                    continue;
                }
                if length < 2.4 {
                    if self.recent.len() == PAIRS {
                        self.recent.pop_front();
                    }
                    self.recent.push_back(Segment {
                        start,
                        end,
                        age: 0.,
                        width,
                        strength: if wet && !loose {
                            if drive.skid() {
                                0.73
                            } else {
                                0.51
                            }
                        } else if front {
                            0.75
                        } else if drive.skid() {
                            1.
                        } else {
                            0.83
                        },
                        life: if wet && !loose {
                            if drive.skid() {
                                13.
                            } else {
                                9.
                            }
                        } else {
                            SECONDS
                        },
                    });
                }
                path.start = end;
            }
        }
        self.sliding.retain(|path| path.seen);
    }

    /// Rebase saved tracks from the neighbouring blocks to this camera.
    /// The scratch vector retains its capacity between frames.
    pub fn survey(
        &mut self,
        ruts: &game_sim::mobpit::street::ruts::Ruts,
        origin: [f32; 2],
        eye: [f32; 2],
    ) {
        for rut in ruts.newest() {
            let strips = rut.strips().map(|[ax, ay, bx, by]| {
                [
                    origin[0] + ax,
                    origin[1] - ay,
                    origin[0] + bx,
                    origin[1] - by,
                ]
            });
            let center = |i: usize| strips.iter().map(|s| s[i] + s[i + 2]).sum::<f32>() * 0.25;
            let [x, z] = [center(0), center(1)];
            let d = (x - eye[0]).powi(2) + (z - eye[1]).powi(2);
            if d <= 42. * 42. {
                let strength = (0.39 + f32::from(rut.depth_mm) * 0.014).min(1.);
                self.soil.push((
                    d,
                    [
                        [x, z, strength, -0.001 * f32::from(rut.width_mm)],
                        strips[0],
                        strips[1],
                    ],
                ));
            }
        }
    }

    pub fn write(&mut self, rows: &mut [[f32; 4]], x: f64, z: f64) -> f32 {
        let slots = rows.as_chunks_mut::<3>().0;
        // Fresh contacts cover the distance between server updates. Keep
        // room for confirmed impressions even on a very long slide.
        let live = self
            .recent
            .len()
            .min(slots.len() - self.soil.len().min(slots.len() / 2));
        for (line, vectors) in self.recent.iter().rev().zip(&mut slots[..live]) {
            let project = |a: Axle, s| {
                [
                    (a.at[0] - x + s * a.side[0]) as f32,
                    (a.at[1] - z + s * a.side[1]) as f32,
                ]
            };
            let strip = |side| {
                let [ax, az] = project(line.start, side);
                let [bx, bz] = project(line.end, side);
                [ax, az, bx, bz]
            };
            let [ax, az] = project(line.start, 0.);
            let [bx, bz] = project(line.end, 0.);
            *vectors = [
                [
                    (ax + bx) * 0.5,
                    (az + bz) * 0.5,
                    line.strength * (2. - 2. * line.age / line.life).min(1.),
                    line.width,
                ],
                strip(-1.),
                strip(1.),
            ];
        }
        self.soil.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (target, (_, saved)) in slots[live..].iter_mut().zip(&self.soil) {
            *target = *saved;
        }
        (live + self.soil.len()).min(slots.len()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spray_needs_liquid_water_and_a_moving_wheel() {
        let surface = |wetness, frost| {
            Surface::new(distributed_game_world::weather::Atmosphere {
                wetness,
                frost,
                ..Default::default()
            })
        };
        let dry = surface(0., 0.);
        let frozen = surface(1., 0.5);
        let wet = surface(0.8, 0.);
        assert_eq!(dry.dry, 1.);
        assert_eq!(dry.spray(12., true), 0.);
        assert_eq!(frozen.dry, 0.);
        assert_eq!(frozen.spray(12., true), 0.);
        assert_eq!(wet.dry, 0.);
        assert_eq!(wet.spray(0., true), 0.);
        assert!(wet.spray(6., false) > 0.);
        assert!(wet.spray(6., true) > wet.spray(6., false));
    }

    #[test]
    fn soil_takes_a_rut_at_cruise_and_hard_braking_marks_both_axles() {
        let mut marks = Marks::default();
        assert!(marks.is_empty());
        for loose in [true, false] {
            for x in [0., 1.06] {
                let drive = Drive(if loose {
                    121
                } else {
                    121 | (1 << 29) | (1 << 31)
                });
                marks.update(
                    7,
                    0.07,
                    std::iter::once(Contact {
                        key: 121,
                        drive,
                        x,
                        z: 0.,
                        loose,
                        wet: false,
                        hand: false,
                    }),
                );
            }
        }
        assert_eq!(marks.recent.len(), 3);
        assert!(marks.recent[0].width < 0. && marks.recent[2].width > 0.);
        assert!((marks.recent[2].end.at[0] - marks.recent[1].end.at[0] - 2.58).abs() < 0.001);
    }

    #[test]
    fn switching_vehicle_ids_never_connects_two_wheel_paths() {
        let mut marks = Marks::default();
        for (id, x) in [(121, 0.), (121, 0.3), (122, 0.8), (122, 1.2)] {
            let drive = Drive::new(id, 0., 0.);
            marks.update(
                7,
                0.05,
                std::iter::once(Contact {
                    key: 1,
                    drive,
                    x,
                    z: 0.,
                    loose: false,
                    wet: true,
                    hand: false,
                }),
            );
        }
        assert!(marks.recent.is_empty());
    }

    #[test]
    fn free_rolling_wet_tyres_leave_short_lived_tracks_but_motion_gaps_do_not() {
        let mut marks = Marks::default();
        let drive = Drive::new(121, 0., 0.);
        let contact = |x, wet| Contact {
            key: 1,
            drive,
            x,
            z: 0.,
            loose: false,
            wet,
            hand: false,
        };
        for x in [0., 0.4, 0.8] {
            marks.update(7, 0.05, std::iter::once(contact(x, true)));
        }
        assert_eq!(marks.recent.len(), 1);
        assert!(marks.recent[0].width > 0.);
        assert_eq!(marks.recent[0].life, 9.);
        marks.update(7, 0.016, std::iter::once(contact(2.1, true)));
        assert_eq!(marks.recent.len(), 1);
        marks.update(7, 0.05, std::iter::once(contact(2.6, true)));
        assert_eq!(marks.recent.len(), 2);
        marks.update(7, 0.05, std::iter::once(contact(3.1, false)));
        assert_eq!(marks.recent.len(), 2);
        marks.update(7, 10., std::iter::empty());
        assert!(marks.is_empty());
    }

    #[test]
    fn a_late_arrival_sees_confirmed_grooves_in_the_nearest_block_first() {
        use game_sim::mobpit::earth::Excavation;
        let mut bytes = vec![255, 255, 1];
        for c in [0_i16, 77, 0, -77, 100, 77, 100, -77] {
            bytes.extend(c.to_le_bytes());
        }
        bytes.extend([113, 24]);
        let saved = Excavation::unpack(&bytes).unwrap();
        let mut marks = Marks::default();
        let mut packet = [[0.; 4]; ROWS];
        for x in [120., 40., 0.] {
            marks.survey(&saved.ruts, [x, 0.], [10., 0.]);
        }
        assert_eq!(marks.write(&mut packet, 0., 0.), 2.);
        assert_eq!(packet[0][0], 0.5);
        assert!(packet[0][3] < 0.);
        assert_eq!(packet[1], [0., -0.77, 1., -0.77]);
        assert_eq!(packet[5], [40., 0.77, 41., 0.77]);
        assert!(
            !marks.is_empty(),
            "the next room must clear the old contacts"
        );
        marks.update(7, 0.1, std::iter::empty());
        assert!(marks.is_empty());
        assert_eq!(marks.write(&mut packet, 0., 0.), 0.);
    }

    #[test]
    fn only_link_observed_slides_and_rebase_both_tyres_across_a_block() {
        let mut marks = Marks::default();
        let mut packet = [[0.; 4]; ROWS];
        let mut step = |brake: bool, x: f64, dt| {
            let drive = Drive(121 | 1 << 29 | (u32::from(brake) << 31));
            marks.update(
                7,
                dt,
                std::iter::once(Contact {
                    key: 121,
                    drive,
                    x,
                    z: 0.,
                    hand: true,
                    loose: false,
                    wet: false,
                }),
            );
            let n = marks.write(&mut packet, 40., 0.);
            (n, packet)
        };
        assert_eq!(step(false, 16., 0.1).0, 0.);
        assert_eq!(step(false, 17., 0.1).0, 0.);
        assert_eq!(step(true, 19.7, 0.1).0, 0.);
        let (n, data) = step(true, 20.3, 0.1);
        assert_eq!(n, 1.);
        assert!((data[1][0] + 21.59).abs() < 0.001);
        assert!((data[1][2] - data[1][0] - 0.6).abs() < 0.001);
        assert_eq!(data[1][1], -data[2][1]);
        assert_eq!(data[2][1], half_track(Kind::Car));
        assert_eq!(step(true, 35., 0.1).0, 1.);
        step(false, 35.5, 0.1);
        assert_eq!(step(true, 36., 0.1).0, 1.);
        for i in 1..=PAIRS as u16 + 2 {
            step(true, 36. + f64::from(i), 0.1);
        }
        assert_eq!(step(false, 71., 0.1).0, PAIRS as f32);
        assert_eq!(step(false, 71., SECONDS).0, 0.);
    }
}
