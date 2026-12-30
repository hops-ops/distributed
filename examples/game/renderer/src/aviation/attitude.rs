//! Render the fuselage, hinges and pilot from the same pose. The room
//! describes orientation with three angles but crossing a pole can change
//! two of those angles by pi in a single tick.
use super::ramp;
use game_sim::mobpit::airfield::{kind, Kind, Pilot};
use glam::{DQuat as Q, DVec2, DVec3 as V, EulerRot};

pub fn rotation(p: Pilot) -> Q {
    Q::from_euler(EulerRot::YZX, p.yaw.into(), p.pitch.into(), p.bank.into())
}

pub fn smooth(old: Pilot, new: &mut Pilot, t: f64) {
    let orientation = rotation(old).slerp(rotation(*new), t).normalize();
    let (heading, pitch, bank) = orientation.to_euler(EulerRot::YZX);
    new.yaw = heading as f32;
    new.pitch = pitch as f32;
    new.bank = bank as f32;
    new.turn = old.turn + (new.turn - old.turn) * t as f32;
}

/// Same grip travel whether upright, inverted, or halfway through a loop.
/// In ordinary assisted flight the trimmed attitude follows the stick.
pub fn deflection(p: Pilot) -> DVec2 {
    let travel = match kind(p.slot) {
        Kind::Plane => DVec2::new(1.12, 0.47),
        Kind::Helicopter => DVec2::new(0.42, 0.39),
    };
    if let Some([roll, pull]) = p.surfaces {
        travel * DVec2::new(roll.into(), pull.into()) / 7.
    } else {
        DVec2::new(p.bank.into(), p.pitch.into()).clamp(-travel, travel)
    }
}

pub fn stick(axes: DVec2) -> Q {
    Q::from_rotation_z(axes.y * 0.76) * Q::from_rotation_x(axes.x * 0.42)
}

/// Frame the whole swept airframe during a rotation. A sphere about
/// this point bounds every roll angle without pumping the zoom twice
/// per revolution. Use the narrower side for a portrait viewport.
pub fn clearance(kind: Kind, aspect: f64, fov: f64) -> (V, f64) {
    let (center, radius) = match kind {
        Kind::Helicopter => (V::new(-1.1, 2.13, 0.), 6.56),
        Kind::Plane => (V::new(0., 1.93, 0.), 5.72),
    };
    let tangent = (fov.to_radians() * 0.5).tan() * aspect.clamp(0.12, 1.) * 0.9;
    (center, radius * (1. + tangent.recip().powi(2)).sqrt())
}

/// An unbanked frame trailing the aircraft. Carry the old up vector
/// around the bend instead of constructing a new horizon at each tick.
/// A roll stays visible against the horizon and a loop can go through
/// the zenith without changing which side of the tail we see.
#[derive(Default)]
pub struct Pursuit {
    frame: Option<Q>,
    righting: f64,
    coast: f64,
}

impl Pursuit {
    pub fn track(&mut self, pilot: Pilot, body: Q, velocity: V, dt: f64) -> Q {
        let rotor = kind(pilot.slot) == Kind::Helicopter;
        let previous = self
            .frame
            .unwrap_or_else(|| Q::from_rotation_y(f64::from(pilot.yaw)));
        let from = previous * V::X;
        let nose = body * V::X;
        let to = if rotor {
            // Stay on the flight path while the rotorcraft pivots about
            // the mast. On returning to hover, follow its heading again.
            if pilot.surfaces.is_some() {
                from.with_y(0.).normalize_or(V::X)
            } else {
                nose.with_y(nose.y * 0.34).normalize_or(from)
            }
        } else {
            let path = velocity.normalize_or(nose);
            nose.lerp(path, 0.18 * ramp(8., 31., velocity.length()))
                .normalize_or(nose)
        };
        let arc = if from.dot(to) < -0.99999 {
            Q::from_axis_angle(previous * V::Y, std::f64::consts::PI)
        } else {
            Q::from_rotation_arc(from, to)
        };
        let chase = 1. - (-dt * if rotor { 5.8 } else { 8.2 }).exp();
        let mut frame = (Q::IDENTITY.slerp(arc, chase) * previous).normalize();
        let forward = frame * V::X;
        let up = frame * V::Y;
        let horizon = V::Y - forward * forward.y;
        if !rotor && pilot.surfaces.is_some_and(|[_, pitch]| pitch.abs() > 1) {
            self.coast = 0.38;
        } else {
            self.coast = (self.coast - dt).max(0.);
        }
        // When a half loop ends inverted, let the pilot settle before
        // restoring the ground to the bottom of the external view.
        let level = ramp(0.32, 0.87, horizon.length()) * (1. - ramp(0., 0.28, self.coast));
        let mut angle = forward.dot(up.cross(horizon)).atan2(up.dot(horizon));
        if angle.abs() > 2.85 && self.righting != 0. {
            angle = angle.abs().copysign(self.righting);
        }
        if level > 0.001 {
            self.righting = angle;
            let correction = (angle * (1. - (-dt * 4.2).exp())).clamp(-dt * 1.75, dt * 1.75);
            frame = (frame * Q::from_rotation_x(correction * level)).normalize();
        }
        self.frame = Some(frame);
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    #[test]
    fn swept_aircraft_fit_the_chase_view_in_portrait_and_landscape() {
        use crate::aviation::Airframe;
        for kind in [Kind::Helicopter, Kind::Plane] {
            let mesh = Airframe::build(kind);
            for (aspect, fov) in [(0.46, 71.), (1., 59.), (1.6, 50.), (2.3, 69.)] {
                let (centre, boom) = clearance(kind, aspect, fov);
                let view = (fov.to_radians() * 0.5).tan() * aspect.min(1.);
                let radius = boom * view.atan().sin();
                for (part, surface) in &mesh.sections {
                    let max = surface
                        .points
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|p| V::from_array(p.map(f64::from)).distance(centre))
                        .fold(0., f64::max);
                    assert!(max < radius, "{kind:?} {part:?}: {max} > {radius}");
                }
            }
        }
    }

    fn pose(q: Q) -> Pilot {
        let (yaw, pitch, bank) = q.to_euler(EulerRot::YZX);
        Pilot {
            slot: 2,
            yaw: yaw as f32,
            pitch: pitch as f32,
            bank: bank as f32,
            ..Pilot::default()
        }
    }

    #[test]
    fn smoothing_preserves_the_short_arc_at_the_roll_seam_and_both_poles() {
        for (axis, mid) in [(V::X, PI), (V::Z, PI / 2.), (V::Z, -PI / 2.)] {
            let q = |angle| Q::from_rotation_y(0.73) * Q::from_axis_angle(axis, angle);
            let mut current = pose(q(mid + 0.061));
            smooth(pose(q(mid - 0.061)), &mut current, 0.5);
            assert!(rotation(current).dot(q(mid)).abs() > 0.999999);
        }
    }

    #[test]
    fn chase_shows_a_roll_and_tracks_a_loop_continuously_at_different_frame_rates() {
        for hz in [24, 60, 120] {
            let dt = 1. / hz as f64;
            for roll in [true, false] {
                let mut follow = Pursuit::default();
                let mut prior = Q::IDENTITY;
                for i in 0..=5 * hz {
                    let angle = TAU * (i as f64 * dt / 4.).min(1.);
                    let body = if roll {
                        Q::from_rotation_x(angle)
                    } else {
                        Q::from_rotation_z(angle)
                    };
                    let mut p = pose(body);
                    p.surfaces = Some(if roll { [7, 0] } else { [0, 7] });
                    let frame = follow.track(p, body, body * V::X * 53., dt);
                    assert!(frame.dot(prior).abs() > 0.999, "{hz} {i} {frame}");
                    assert!((frame * V::X).dot(body * V::X) > 0.97);
                    if roll {
                        assert!((frame * V::Y).y > 0.999);
                    }
                    prior = frame;
                }
                assert!((prior * V::Y).y > 0.999);
            }
        }
    }

    #[test]
    fn half_loop_releases_to_a_level_horizon_without_breaking_inverted_control() {
        let body = Q::from_rotation_z(PI);
        let mut p = pose(body);
        p.surfaces = Some([0, 0]);
        let mut follow = Pursuit {
            frame: Some(body),
            ..Default::default()
        };
        let mut prior = body;
        for _ in 0..240 {
            let frame = follow.track(p, body, -V::X * 53., 1. / 60.);
            assert!(frame.dot(prior).abs() > 0.9998);
            prior = frame;
        }
        assert!((prior * V::Y).y > 0.999);
        assert_eq!(stick(deflection(p)), Q::IDENTITY);
    }
}
