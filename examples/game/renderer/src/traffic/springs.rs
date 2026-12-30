//! Sprung body riding on four independent tyre contacts, in world metres.
//! The spring state survives a change of room origin. Only the unsprung
//! part of the travel goes to the wheel shader, in chassis coordinates.
use super::Kind;

/// Rounded paving lip, lowered at the zebra ramps. Match the two radii
/// in city.wgsl. It compresses a tyre but never blocks movement.
pub(crate) fn kerb(x: f32, y: f32) -> f32 {
    let edge = |d: f32| (4.06 - d.abs()).max(d.abs() - 16.35).max(0.);
    let gap = (edge(x).hypot(edge(y)) - 1.).abs();
    let ramp = (x.abs().max(y.abs()) - 4.72).abs() < 0.82;
    let t = (1. - gap / 0.22).max(0.);
    t * t * (3. - 2. * t) * if ramp { 0.012 } else { 0.061 }
}

#[derive(Default)]
pub(crate) struct Springs {
    axle: Option<[f64; 4]>,
    velocity: [f64; 4],
}

#[derive(Debug)]
pub(crate) struct Support {
    pub pitch: f64,
    pub bank: f64,
    pub rise: f64,
    pub travel: [f32; 4],
}

impl Springs {
    /// Solve a damped spring with a constant target over the frame.
    /// Long gaps and teleports start at rest on the new surface.
    fn advance(&mut self, target: [f64; 4], dt: f64, truck: bool) -> [f64; 4] {
        let mut axle = self.axle.unwrap_or(target);
        if !(0.0..0.21).contains(&dt) || axle.iter().zip(target).any(|(a, b)| (a - b).abs() > 0.65)
        {
            axle = target;
            self.velocity = [0.; 4];
        } else if axle != target || self.velocity != [0.; 4] {
            let omega: f64 = if truck { 10.5 } else { 13.7 };
            let drag = 0.62 * omega;
            let rate = (omega * omega - drag * drag).sqrt();
            let decay = (-drag * dt).exp();
            let (sin, cos) = (rate * dt).sin_cos();
            for ((y, v), resting) in axle.iter_mut().zip(&mut self.velocity).zip(target) {
                let x = *y - resting;
                let offset = decay * (x * cos + (*v + drag * x) * sin / rate);
                *v = decay * (*v * cos - (drag * *v + omega * omega * x) * sin / rate);
                let limited = offset.clamp(-0.106, 0.137);
                if offset != limited {
                    *v *= 0.28;
                }
                *y = resting + limited;
            }
        }
        self.axle = Some(axle);
        axle
    }

    /// Front left, front right, rear left, rear right. Fit a plane to
    /// the sprung corners. A rut under one wheel need not twist the cabin.
    pub fn support(
        &mut self,
        kind: Kind,
        floor: f64,
        bed: [f64; 4],
        half: f64,
        track: f64,
        dt: f64,
    ) -> Support {
        let [fl, fr, rl, rr] = self.advance(bed, dt, kind == Kind::Truck);
        let pitch = ((fl + fr - rl - rr) * 0.25).atan2(half).clamp(-0.64, 0.64);
        let bank = ((fl + rl - fr - rr) * 0.25).atan2(track).clamp(-0.55, 0.55);
        let rise = ((fl + fr + rl + rr) * 0.25 - floor).clamp(-0.10, 0.24);
        let (s, c) = pitch.sin_cos();
        let (tilt, up) = bank.sin_cos();
        let travel = std::array::from_fn(|i| {
            let front = if i < 2 { half } else { -half };
            let right = if i % 2 == 0 { -track } else { track };
            let body = floor + rise + front * s - right * tilt * c;
            let height = (bed[i] - body) / (up * c);
            height.clamp(-0.137, 0.106) as f32
        });
        Support {
            pitch,
            bank,
            rise,
            travel,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_perimeter_lane_and_crosswalks_have_a_driveable_lip() {
        assert_eq!(kerb(0., 1.), 0.);
        assert_eq!(kerb(-18.55, 12.), 0.);
        assert!(kerb(3.06, 9.) > 0.06 && kerb(12., -17.35) > 0.06);
        assert!(kerb(-3.06, 4.72) < 0.02);
    }

    fn on(s: &mut Springs, heights: [f64; 4], dt: f64) -> Support {
        s.support(Kind::Car, 0., heights, 1.29, 0.772, dt)
    }

    #[test]
    fn one_wheel_climbs_before_the_sprung_body_rises_and_does_not_lift_the_other_three() {
        let mut s = Springs::default();
        let _ = on(&mut s, [0.; 4], 0.016);
        let curb = [0.084, 0., 0., 0.];
        let up = on(&mut s, curb, 0.016);
        assert!(up.travel[0] > 0.079 && up.rise < 0.001);
        for h in &up.travel[1..] {
            assert!(h.abs() < 0.002);
        }
        let holding = on(&mut s, curb, 0.09);
        assert!(holding.pitch > 0. && holding.bank > 0. && holding.rise > up.rise);
        let down = on(&mut s, [0.; 4], 0.016);
        assert!(down.rise > 0. && down.travel[0] < 0.);
        for _ in 0..90 {
            let _ = on(&mut s, [0.; 4], 0.016);
        }
        let flat = on(&mut s, [0.; 4], 0.016);
        assert!(flat.rise.abs() < 0.00001 && flat.travel.iter().all(|h| h.abs() < 0.00001));
    }

    #[test]
    fn the_same_ridge_is_stable_across_frame_rates_and_after_a_pause() {
        let drive = |hz: u32| {
            let mut s = Springs::default();
            let dt = 1. / f64::from(hz);
            let _ = on(&mut s, [0.; 4], dt);
            for _ in 1..hz / 10 {
                let _ = on(&mut s, [0.08; 4], dt);
            }
            on(&mut s, [0.08; 4], dt)
        };
        let fast = drive(120);
        assert!((fast.rise - drive(30).rise).abs() < 0.000001);
        assert!(fast.rise > 0.01 && fast.rise < 0.08 && fast.travel[0] > 0.);
        let mut s = Springs::default();
        let _ = on(&mut s, [0.; 4], 0.01);
        let _ = on(&mut s, [0.09; 4], 0.01);
        let settled = on(&mut s, [0.; 4], 0.25);
        assert_eq!(settled.travel, [0.; 4]);
        assert_eq!(on(&mut s, [0.; 4], 0.01).rise, 0.);
    }
}
