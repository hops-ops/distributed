//! Tyre forces act on the velocity in world space. In particular a rear
//! lock can rotate the body well before the front tyres redirect its mass.
//! All state needed to replay a turn lives in the ordinary prediction row.

use super::*;

const RATE: f32 = 50.;

fn approach(from: f32, to: f32, step: f32) -> f32 {
    from + (to - from).clamp(-step, step)
}

impl Drive {
    pub fn yaw_rate(state: PitState) -> f32 {
        state.cd as i8 as f32 / RATE
    }

    pub fn throttle(state: PitState) -> f32 {
        state.buf as i8 as f32 / 127.
    }
}

/// A slope changes the load on the engine, soft ground adds rolling
/// resistance and a frozen lake takes much longer to recover from a skid.
pub(super) struct Surface {
    pub grip: f32,
    pub drag: f32,
    pub downhill: f32,
    pub loose: bool,
}

impl Vehicle {
    pub(super) fn roll(self, state: PitState, input: PitInput, surface: Surface) -> PitState {
        let kind = self.drive.kind().unwrap();
        let s = kind.chassis();
        let [fx, fy] = self.drive.axis();
        let forward = state.vx * fx + state.vy * fy;
        let initial = length(state.vx, state.vy);
        let speed = initial.copysign(forward);
        let pedal = (input.my as f32 / 127.).clamp(-1., 1.);
        let opposed = initial > 0.06 && speed * pedal < 0.;
        let brake = input.attack() || input.jump() || input.buttons & PitInput::INTERACT != 0;
        let hand = input.buttons & PitInput::DASH != 0 || input.guard();
        let pressure = if brake {
            1.
        } else if opposed {
            pedal.abs()
        } else {
            0.
        };
        let locking = hand && kind.enclosed();
        let stopping = pressure > 0. || (hand && !locking);
        let hard = pressure > 0.85 || hand;
        // First-order driveline response removes the on/off lurch of a key
        // tap. A brake input cuts torque immediately. A locked rear axle
        // still allows power to be put down while steering into a drift.
        let request = if stopping { 0. } else { pedal };
        let engine = if request == 0. {
            0.
        } else {
            let last = Drive::throttle(state);
            last + (request - last) * if kind.enclosed() { 0.34 } else { 0.50 }
        };
        let reverse = engine < 0.;
        let top = if reverse { s.reverse } else { s.speed };
        let pull = if reverse { s.pull.min(3.45) } else { s.pull };
        let wear = Panels(self.dents);
        let flat = if kind.enclosed() && self.dents != 0 {
            wear.tyres().into_iter().fold(0., f32::max)
        } else {
            0.
        };
        let adhesion = surface.grip * (1. - 0.26 * flat);
        let torque = engine
            * pull
            * (1. - 0.60 * (initial / top).powi(2)).max(0.1)
            * (1. - 0.48 * wear.engine());
        let grip = s.grip * adhesion;
        let powered = matches!(
            kind,
            Kind::Car | Kind::Truck | Kind::Motorcycle | Kind::Moped
        );
        // Under hard acceleration the driven axle can put only part of
        // the requested torque into loose earth. As speed builds, wheel
        // speed and road speed meet again.
        let traction_limit = if powered && surface.loose {
            grip * (0.50 + 0.56 * (initial / top).min(1.))
        } else {
            grip
        };
        let spinning = torque.abs() > traction_limit + 0.06;
        let service = if hand && !locking {
            0.85f32.max(pressure)
        } else {
            pressure
        };
        let brakes = s.brakes * service.max(if locking { 0.49 } else { 0. });
        let slip0 = (state.vy * fx - state.vx * fy).abs();
        let scrub = flat * (0.64 + 0.082 * initial);
        let drag = s.drag + speed * speed * 0.0036 + surface.drag + slip0 * 0.12 + scrub;
        let rolling = approach(speed, 0., DT * (brakes * adhesion + drag));
        let mut speed = if stopping {
            rolling
        } else {
            let thrust = torque.clamp(-traction_limit, traction_limit);
            let down = if rolling.abs() > 0.05 || thrust.abs() > 0.01 {
                surface.downhill
            } else {
                0.
            };
            // An assisted low gear keeps a bicycle or board moving on a hill.
            let load = down.clamp(-0.58 * pull, 0.58 * pull);
            rolling + (thrust + load) * DT
        };
        speed = speed.clamp(-s.reverse, s.speed);
        // Steering angle, chassis yaw and direction of motion have three
        // different response times. Countersteer can catch a slide before
        // the steering rack has returned all the way to centre.
        let target =
            (-(input.mx as f32 / 127.) + wear.alignment() * (initial / 5.).min(1.)).clamp(-1., 1.);
        let last = self.drive.steer();
        let centring = last * target <= 0.;
        let rack = s.response * if centring { 1.42 } else { 1. };
        let wheel = approach(
            last,
            target,
            (rack * DT).min((last - target).abs() * 0.38 + 0.012),
        );
        // Steering can move the rack in the air. Brakes can lock the
        // wheels. Neither can redirect the centre of mass until landing.
        if !state.grounded() {
            let mut drive = Drive::new(
                self.drive.id(),
                self.drive.yaw() + Drive::yaw_rate(state) * DT,
                wheel,
            );
            drive.0 |= (u32::from(stopping || hand) << 29)
                | (u32::from(engine.abs() > 0.02) << 30)
                | (u32::from(hard) << 31);
            return PitState {
                x: state.x + state.vx * DT,
                y: state.y + state.vy * DT,
                drive: drive.0,
                buf: (engine * 127.).round() as i8 as u8,
                held: hand,
                ..state
            };
        }
        let rear = match kind {
            Kind::Skateboard | Kind::Skates => 0.,
            _ => 0.5 * s.axles,
        };
        let curvature = libm::tanf(wheel * s.lock) / s.axles;
        let path = curvature / (1. + (curvature * rear).powi(2)).sqrt();
        let fast = ((initial - 2.) / 5.).clamp(0., 1.);
        // Share the tyre budget between longitudinal force and cornering.
        // Beyond peak grip, keep a little lateral friction during a slide.
        let longitudinal = if stopping {
            service * 0.86
        } else {
            0.76 * (torque.abs() / grip.max(0.01)).min(1.)
        };
        let available = grip * (1. - longitudinal * longitudinal).sqrt();
        let yaw_grip = if locking {
            s.grip * (1. + 1.05 * fast)
        } else {
            available
        };
        let limit = (yaw_grip / speed.abs().max(0.5)).min(2.38);
        let desired = speed * path * if locking { 1. + fast * 0.45 } else { 1. };
        // A progressively slower steering ratio at speed preserves useful
        // analogue travel instead of hitting full lock on tiny inputs.
        let scale = (speed * speed * s.lock / (s.axles * yaw_grip.max(0.3))).max(1.);
        let requested = (desired / (1. + (scale - 1.) * 0.82)).clamp(-limit, limit);
        let yaw0 = Drive::yaw_rate(state);
        let ease = if kind.enclosed() {
            0.51 - 0.18 * fast
        } else {
            0.56
        };
        let mut yaw = yaw0 + (requested - yaw0) * ease;
        if speed.abs() < 0.05 || (requested.abs() < 0.001 && yaw.abs() < 0.027) {
            yaw = 0.;
        }
        let mut drive = Drive::new(self.drive.id(), self.drive.yaw() + yaw * DT, wheel);
        let [fx, fy] = drive.axis();
        // A rolling rear tyre follows the chassis. The velocity at the
        // centre includes its rotation about that contact patch.
        let sin = if speed.abs() > 0.05 {
            (rear * yaw / speed).clamp(-0.45, 0.45)
        } else {
            0.
        };
        let cos = (1. - sin * sin).sqrt();
        let [u, w] = [fx * cos - fy * sin, fy * cos + fx * sin];
        let retained = (speed.abs() / initial.max(0.001)).min(1.);
        let lateral = (state.vy * u - state.vx * w) * retained;
        let traction = if locking {
            grip * (1. - 0.87 * fast)
        } else {
            available
        };
        let slip =
            approach(lateral, 0., traction * DT).clamp(-0.86 * speed.abs(), 0.86 * speed.abs());
        let along = (speed * speed - slip * slip).max(0.).sqrt().copysign(speed);
        let vx = along * u - slip * w;
        let vy = along * w + slip * u;
        let sliding = spinning
            || (hard && initial > if hand { 1.8 } else { 4.2 })
            || (slip.abs() > 0.92 && slip.abs() > 0.14 * initial);
        drive.0 |= (u32::from(stopping || hand) << 29)
            | (u32::from(engine.abs() > 0.02) << 30)
            | (u32::from(sliding) << 31);
        PitState {
            x: state.x + vx * DT,
            y: state.y + vy * DT,
            vx,
            vy,
            drive: drive.0,
            cd: (yaw * RATE).round() as i8 as u8,
            buf: (engine * 127.).round() as i8 as u8,
            held: hand,
            ..state
        }
    }
}
