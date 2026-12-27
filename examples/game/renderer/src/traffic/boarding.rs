//! One clock for the door hinge, avatar IK, camera and latch sounds.
//! Metres in the frame of the chassis, X ahead, Y up and Z right.
use super::Kind;
use game_sim::mobpit::street::{Boarding, Seat};

pub(crate) fn ease(a: f64, b: f64, t: f64) -> f64 {
    let s = ((t - a) / (b - a)).clamp(0., 1.);
    s * s * (3. - 2. * s)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Passage {
    pub seat: Seat,
    pub door: Seat,
    /// Zero on the pavement, one seated, in both directions.
    pub t: f64,
    pub angle: f64,
    pub along: f64,
    pub right: f64,
    pub pulled: bool,
    pub exiting: bool,
}

impl Passage {
    pub fn seated(seat: Seat) -> Self {
        Self {
            seat,
            door: seat,
            t: 1.,
            angle: 0.,
            along: 0.,
            right: 0.,
            pulled: false,
            exiting: false,
        }
    }
    pub fn at(kind: Kind, seat: Seat, b: Boarding, left: f64) -> Self {
        let duration = f64::from(b.ticks(kind));
        let left = left.clamp(0., duration);
        let settled = if b.exiting { left } else { duration - left };
        // Longer walks to the door don't slow down the hinge or the sit.
        let base = f64::from(
            Boarding {
                along: kind.doorway(),
                ..b
            }
            .ticks(kind),
        );
        let split = duration - base * 0.78;
        let t = if settled < split {
            0.22 * settled / split
        } else {
            0.22 + 0.78 * (settled - split) / (duration - split)
        };
        let right = if b.right.abs() < 0.1 {
            seat.right()
        } else {
            b.right > 0.
        };
        let door = Seat::ALL[2 * usize::from(seat.rear()) + usize::from(right)];
        let angle = if kind.enclosed() {
            let swing = if door.rear() { 1.24 } else { 1.12 };
            swing * ease(0.18, 0.41, t) * (1. - ease(0.765, 0.978, t))
        } else {
            0.
        };
        Self {
            seat,
            door,
            t,
            angle,
            along: b.along.into(),
            right: b.right.into(),
            pulled: b.pulled,
            exiting: b.exiting,
        }
    }
    /// Hinge locations match door indices 16..19 in traffic.wgsl.
    pub fn handle(self, kind: Kind, inside: bool) -> [f64; 3] {
        let sign = f64::from(self.door.side());
        let (pivot, flank, length, height) = match kind {
            Kind::Truck => (2.57, 0.933, 1.112, 1.13),
            _ if self.door.rear() => (-0.23, 0.875, 0.797, 0.763),
            _ => (0.853, 0.875, 0.902, 0.773),
        };
        let length = if inside { length * 0.77 } else { length };
        let (s, c) = self.angle.sin_cos();
        let depth = if inside { -0.108 } else { 0.037 };
        [
            pivot - length * c + depth * s,
            height,
            sign * (flank + length * s + depth * c),
        ]
    }
    pub fn chair(self, kind: Kind) -> [f64; 3] {
        let side = f64::from(self.seat.side());
        match kind {
            Kind::Truck => [1.689, 1.085, 0.39 * side],
            _ if self.seat.rear() => [-0.949, 0.491, 0.354 * side],
            _ => [0.084, 0.498, 0.361 * side],
        }
    }
}

impl Passage {
    /// Pelvis in chassis coordinates, with the angle into the cabin and a
    /// forward bend. Clear the swinging tip before crossing the threshold.
    pub fn pelvis(self, kind: Kind, height: f64) -> ([f64; 3], f64, f64) {
        let t = self.t;
        let side = f64::from(self.door.side());
        let meet = ease(0., 0.205, t);
        let transfer = ease(0.386, 0.787, t);
        let duck = ease(0.26, 0.53, t) * (1. - ease(0.72, 0.91, t));
        let stumble = if self.pulled {
            ease(0., 0.15, t) * (1. - ease(0.2, 0.51, t))
        } else {
            0.
        };
        let mix = |a: f64, b: f64, s: f64| a + (b - a) * s;
        let (door, final_position, reach) = if kind.enclosed() {
            let mut chair = self.chair(kind);
            chair[1] -= ((height - 1.) * 0.71).clamp(-0.022, 0.078);
            let door = match kind {
                Kind::Truck => [1.272, 1.496],
                _ if self.door.rear() => [-1.305, 1.429],
                _ => [-0.267, 1.461],
            };
            (door, chair, 0.94)
        } else {
            let [x, y, _] = super::seat(kind).map(f64::from);
            let stand = matches!(kind, Kind::Skateboard | Kind::Skates);
            (
                [-0.224, if stand { 0.315 } else { 0.47 }],
                if stand {
                    [0., 0.91, 0.]
                } else {
                    [x, y + 0.102, 0.]
                },
                0.38,
            )
        };
        let open = ease(0.185, 0.34, t) * (1. - ease(0.354, 0.62, t));
        let start = door[0] - open * if kind.enclosed() { 0.146 } else { 0. };
        let hips_x =
            mix(mix(self.along, start, meet), final_position[0], transfer) - 0.11 * stumble;
        let hips_z = mix(
            mix(self.right, side * (door[1] + 0.072 * open), meet),
            final_position[2],
            transfer,
        );
        let step = if kind == Kind::Truck {
            0.293 * ease(0.25, 0.54, t) * (1. - ease(0.565, 0.763, t))
        } else if kind.enclosed() {
            -0.118 * duck
        } else {
            0.062 * duck
        };
        let hips_y =
            mix(0.945 * height, final_position[1], ease(0.435, 0.714, t)) + step - 0.253 * stumble;
        let turn = side * (0.36 + reach * ease(0., 0.17, t)) * (1. - ease(0.32, 0.62, t))
            - side * 0.37 * duck;
        let bend = 0.072 + duck * if kind.enclosed() { 0.621 } else { 0.282 } + 0.23 * stumble;
        ([hips_x, hips_y, hips_z], turn, bend)
    }
}
/// Hand target relative to the person outside the car, in their local
/// frame (+Z forward). Both players use the same door and transfer time.
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reach {
    pub point: [f64; 3],
    pub t: f64,
    pub side: f64,
}

#[derive(Default)]
pub(crate) struct Clock {
    last: Option<(u8, bool, f64)>,
    open: bool,
    cue: Option<(u32, bool, f64)>,
}
impl Clock {
    /// Smooth the gaps between command ticks. Never predict beyond the
    /// next tick, or replay a handle sound on a small correction.
    pub fn sample(
        &mut self,
        id: u8,
        kind: Kind,
        seat: Seat,
        data: Option<Boarding>,
        dt: f64,
        serial: &mut u32,
    ) -> Passage {
        let p = if let Some(b) = data {
            let raw = f64::from(b.remaining);
            let left = match self.last {
                Some((plate, out, last))
                    if plate == id && out == b.exiting && (raw - last).abs() < 5. =>
                {
                    (last - 30. * dt).clamp(raw - 1., raw + 0.65).min(last)
                }
                _ => raw,
            };
            self.last = Some((id, b.exiting, left));
            Passage::at(kind, seat, b, left)
        } else {
            self.last = None;
            Passage::seated(seat)
        };
        let open = p.angle > if self.open { 0.033 } else { 0.085 };
        if self.open != open {
            *serial = serial.wrapping_add(1);
            self.cue = Some((
                serial.wrapping_mul(0x9e37_79b9) ^ u32::from(id).rotate_left(16),
                open,
                0.16,
            ));
            self.open = open;
        } else if let Some((_, _, left)) = &mut self.cue {
            *left -= dt;
            if *left <= 0. {
                self.cue = None;
            }
        }
        p
    }
    pub fn cue(&self) -> Option<(u32, bool)> {
        self.cue.map(|(id, open, _)| (id, open))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn either_pavement_opens_the_matching_leaf_and_latches_once() {
        for kind in [Kind::Car, Kind::Truck] {
            for seat in Seat::ALL {
                if kind.seats() & seat.mask() == 0 {
                    continue;
                }
                for exiting in [true, false] {
                    for sign in [-1., 1.] {
                        let mut b = Boarding {
                            exiting,
                            remaining: 1,
                            right: 1.42 * sign,
                            along: -1.8,
                            pulled: false,
                        };
                        let mut clock = Clock::default();
                        let mut serial = 0;
                        let mut peak = 0_f64;
                        for count in (1..=b.ticks(kind)).rev() {
                            b.remaining = count;
                            for _ in 0..3 {
                                let p =
                                    clock.sample(121, kind, seat, Some(b), 1. / 90., &mut serial);
                                assert_eq!(p.door.right(), sign > 0.);
                                assert_eq!(p.door.rear(), seat.rear());
                                assert_eq!(p.exiting, exiting);
                                let (hips, turn, pitch) = p.pelvis(kind, 1.);
                                assert!(hips.into_iter().all(f64::is_finite));
                                assert!(turn.abs() < 1.5 && pitch < 1.1);
                                if p.t > 0.99 {
                                    assert!((hips[2] - p.chair(kind)[2]).abs() < 0.01);
                                    assert_eq!(p.angle, 0.);
                                }
                                if p.angle > 1. {
                                    assert!(clock.cue().is_none_or(|(_, opening)| opening));
                                    assert!(p.handle(kind, false)[2] * f64::from(sign) > 1.5);
                                }
                                peak = peak.max(p.angle);
                            }
                        }
                        assert!(peak > 1.);
                        assert_eq!(serial, 2);
                    }
                }
            }
        }
    }
}
