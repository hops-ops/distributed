//! Steering, wheel spin and tread impressions. Keep both contact
//! points in world metres across a handoff and project them to the current
//! floating origin when packing the road shader. No extra draw calls.
use super::{Drive, Kind};
use std::collections::VecDeque;

const PAIRS: usize = 32;
pub(crate) const ROWS: usize = PAIRS * 3;
const SECONDS: f32 = 24.;

pub(crate) fn half_track(kind: Kind) -> f32 {
    match kind {
        Kind::Car => 0.772,
        Kind::Truck => 0.808,
        _ => 0.,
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
}

/// Signed width distinguishes a cut through the soil from a rubber mark.
pub(crate) struct Contact {
    pub drive: Drive,
    pub x: f64,
    pub z: f64,
    pub loose: bool,
    pub hand: bool,
}

#[derive(Default)]
pub(crate) struct Marks {
    seed: Option<u32>,
    sliding: Vec<(u8, bool, bool, Axle, bool)>,
    recent: VecDeque<Segment>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.sliding.is_empty() && self.recent.is_empty()
    }
    pub fn update(&mut self, seed: u32, dt: f32, drivers: impl Iterator<Item = Contact>) {
        if self.seed.replace(seed) != Some(seed) {
            self.sliding.clear();
            self.recent.clear();
        }
        for line in &mut self.recent {
            line.age += dt;
        }
        self.recent.retain(|line| line.age < SECONDS);
        for (.., seen) in &mut self.sliding {
            *seen = false;
        }
        for Contact {
            drive,
            x,
            z,
            loose,
            hand,
        } in drivers
        {
            if !loose && !drive.skid() {
                continue;
            }
            let Some(kind) = drive.kind() else {
                continue;
            };
            let width = match kind {
                Kind::Truck => 0.144,
                Kind::Car => 0.113,
                Kind::Bicycle => 0.034,
                Kind::Motorcycle | Kind::Moped => 0.078,
                Kind::Skateboard | Kind::Skates => 0.038,
            } * if loose { -1. } else { 1. };
            for front in [false, true] {
                if front && (!kind.enclosed() || hand || !drive.skid() || !drive.braking()) {
                    continue;
                }
                let end = Axle::contact(drive, kind, x, z, front);
                let Some((_, _, _, start, seen)) =
                    self.sliding.iter_mut().find(|(id, is_front, earth, a, _)| {
                        *id == drive.id()
                            && *is_front == front
                            && *earth == loose
                            && (a.at[0] - end.at[0]).hypot(a.at[1] - end.at[1]) < 2.7
                    })
                else {
                    self.sliding.push((drive.id(), front, loose, end, true));
                    continue;
                };
                *seen = true;
                let length = (end.at[0] - start.at[0]).hypot(end.at[1] - start.at[1]);
                let turn = (end.side[0] - start.side[0]).hypot(end.side[1] - start.side[1]);
                if length < 0.28 || (turn < 0.04 && length < if loose { 0.91 } else { 0.42 }) {
                    continue;
                }
                if length < 2.4 {
                    if self.recent.len() == PAIRS {
                        self.recent.pop_front();
                    }
                    self.recent.push_back(Segment {
                        start: *start,
                        end,
                        age: 0.,
                        width,
                        strength: if front {
                            0.75
                        } else if drive.skid() {
                            1.
                        } else {
                            0.72
                        },
                    });
                }
                *start = end;
            }
        }
        self.sliding.retain(|(.., seen)| *seen);
    }

    pub fn write(&self, rows: &mut [[f32; 4]], x: f64, z: f64) -> f32 {
        for (line, vectors) in self.recent.iter().zip(rows.as_chunks_mut::<3>().0) {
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
                    line.strength * (2. - 2. * line.age / SECONDS).min(1.),
                    line.width,
                ],
                strip(-1.),
                strip(1.),
            ];
        }
        self.recent.len() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                        drive,
                        x,
                        z: 0.,
                        loose,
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
    fn only_link_observed_slides_and_rebase_both_tyres_across_a_block() {
        let mut marks = Marks::default();
        let mut packet = [[0.; 4]; ROWS];
        let mut step = |brake: bool, x: f64, dt| {
            let drive = Drive(121 | 1 << 29 | (u32::from(brake) << 31));
            marks.update(
                7,
                dt,
                std::iter::once(Contact {
                    drive,
                    x,
                    z: 0.,
                    hand: true,
                    loose: false,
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
