//! Transition between free flight and the animated shoulder. Keep the last
//! pad in owner coordinates, so a jump can turn the player underneath a
//! departing bird without dragging it across the face.
use super::{forward, gain, greeting, right, smooth, talons, wrap, Beat, Frame};
use glam::{DQuat, DVec3};

#[derive(Clone, Copy)]
enum Departure {
    GoAround,
    PushOff,
}

#[derive(Default)]
pub(super) struct Landing {
    rest: f64,
    progress: f64,
    grip: Option<(DVec3, f64)>,
    departure: Option<Departure>,
}

impl Landing {
    pub fn folded(&self) -> f64 {
        smooth(0., 1., self.progress)
    }

    /// A discontinuous change of location invalidates the old bearing.
    /// Preserve the pose if the player was carrying a bird.
    pub fn rebase(&mut self) {
        self.grip = None;
        self.departure = None;
    }

    pub fn advance(&mut self, f: &Frame, beat: &Beat, housed: bool, dt: f64) {
        let resting = beat.action == 0 && (housed || f.socket.is_some() && f.still);
        self.rest = if resting { self.rest + dt } else { 0. };
        let invited = f.socket.is_some() && greeting(u32::from(f.state)) != 0;
        // Always finish a departure before turning back. Accepting a new
        // invitation halfway out could switch shoulders in one frame.
        let arrive = resting && (housed || invited || self.rest > 3.15);
        if arrive && self.departure.is_none() {
            let rate = if housed { 2.43 } else { 0.98 };
            self.progress = (self.progress + dt * rate).min(1.);
            self.grip = f.socket;
            return;
        }
        if self.progress == 0. {
            self.grip = f.socket;
            return;
        }
        self.departure.get_or_insert(if self.progress == 1. {
            Departure::PushOff
        } else {
            Departure::GoAround
        });
        let rate = if beat.dive { 4.37 } else { 2.96 };
        self.progress = (self.progress - dt * rate).max(0.);
        if beat.dive {
            self.progress = self.progress.min(1. - smooth(0., 0.33, beat.t));
        }
        if self.progress == 0. {
            self.departure = None;
            self.grip = f.socket;
        }
    }

    pub fn path(&self, f: &Frame, station: DVec3, course: &mut f64, dt: f64) -> (DVec3, f64) {
        if self.progress == 0. {
            return (station, f.face);
        }
        let (pad, yaw) = self.grip.or(f.socket).unwrap_or((
            right(*course) * 0.24 - forward(*course) * 0.12 + DVec3::Y * 1.43,
            f.face,
        ));
        let shoulder = talons::perched_root(pad, yaw);
        let folded = self.folded();
        // A straight line from the old orbit to a turning shoulder cuts
        // through the keeper. Steer the approach around the same side
        // as the pad, then take off from that bearing.
        let mut approach = station;
        if self.departure.is_none() {
            let follow = gain(21., dt) * smooth(0.18, 0.83, folded);
            let limit = 9.5 * dt;
            let angle = (wrap(yaw - *course) * follow).clamp(-limit, limit);
            *course = if folded == 1. { yaw } else { *course + angle };
            approach = DQuat::from_rotation_y(angle) * station;
        }
        let mut path = approach.lerp(shoulder, folded);
        if matches!(self.departure, Some(Departure::PushOff)) {
            // Spring off the toes before opening the wings. At a sideways
            // jump the brow can turn into the lane immediately. Allow for
            // the glasses plus the folded wing until they clear each other.
            let spring = 0.76 * (1. - self.progress) * self.progress.powi(4);
            let out = right(yaw);
            let turn = f
                .socket
                .map_or(0., |(_, now)| forward(now).dot(out).max(0.));
            let clearance = (0.284 - shoulder.dot(out)).max(0.) * turn * (2. - turn);
            let needed = (clearance - (path - shoulder).dot(out)) * smooth(0.83, 1., folded);
            path += out * spring.max(needed) + DVec3::Y * (0.8 * spring);
        }
        (path, yaw)
    }
}
