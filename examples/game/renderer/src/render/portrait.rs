//! Pet cameras are driven by a dimensionless fraction of the normal
//! player orbit, in both Habitats and the smaller field of view on Grid.
#[cfg(target_arch = "wasm32")]
use super::Vector3;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;

#[derive(Clone, Copy)]
pub(crate) struct Portrait {
    pub center: Vector3,
    pub face: Vector3,
    /// Framing when the whole animal is visible, in metres.
    pub full: f64,
    /// At the closest stop. Independent of wingspan for flying birds.
    pub close: f64,
}

impl Portrait {
    pub const CLOSE: f64 = 0.41;

    /// A full-body portrait must stay clear even on the side of the
    /// orbit that passes through the owner's legs. Pull back for a pair.
    pub fn owner(radius: f64) -> f32 {
        let t = ((radius - 1.14) / 0.38).clamp(0., 1.) as f32;
        t * t * (3. - 2. * t)
    }

    fn zoom(radius: f64) -> f64 {
        let t = ((1. - radius) / (1. - Self::CLOSE)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }

    /// Move from the chest to the head as the player scrolls in.
    pub fn target(&self, radius: f64) -> Vector3 {
        self.center.lerp(self.face, Self::zoom(radius))
    }

    pub fn distance(&self, radius: f64, aspect: f64) -> f64 {
        // Limit the horizontal crop on a narrow screen. Ease off the
        // extra clearance as we approach the face.
        let t = Self::zoom(radius);
        let fit = ((1.22 - 0.37 * t) / aspect.max(0.4)).max(1.);
        let near = self.close / Self::CLOSE;
        radius * (self.full + (near - self.full) * t) * fit
    }
}

/// A brief two-shot during a deliberate greeting. Frame the near side
/// of the pair, including the hand and the pet's face. Work in camera
/// space only, so aiming and movement retain the original player orbit.
#[derive(Clone, Copy)]
pub(crate) struct Pair {
    target: Vector3,
    pub(super) amount: f64,
    turn: f64,
    pitch: f64,
    height: f64,
    width: f64,
    orbit: [f64; 3],
}

impl Pair {
    pub fn new(
        owner: Vector3,
        face: f64,
        kind: u8,
        hand: Option<Vector3>,
        amount: f64,
        stature: f64,
        orbit: [f64; 3],
    ) -> Self {
        use game_sim::mobpit::companion::{CAT, DOG, GOAT};
        let (s, c) = face.sin_cos();
        let right = Vector3::new(s, 0., c);
        let front = Vector3::new(c, 0., -s);
        let side = hand.map_or(1., |p| p.dot(right).signum());
        // Forward and lateral framing, target elevation, and the vertical
        // and horizontal spans in metres. Allow time to fold the wings or
        // lower onto one knee before easing in to the closer composition.
        let (x, z, y, h, w, angle, pitch) = match kind {
            CAT => (
                0.14,
                0.293,
                0.945 - 0.265 * amount,
                2.39 - 0.55 * amount,
                1.31,
                0.424,
                0.331,
            ),
            DOG => (
                0.13,
                0.425,
                1. - 0.035 * amount,
                2.36 - 0.315 * amount,
                1.65,
                0.39,
                0.246,
            ),
            GOAT => (0.14, 0.46, 1.042, 2.42 - 0.272 * amount, 1.78, 0.461, 0.224),
            _ => (
                0.012,
                0.135 + 0.37 * (1. - amount),
                1.67 * stature,
                2.68 - 1.46 * amount,
                2.64 - 1.71 * amount,
                0.233,
                0.172,
            ),
        };
        // From behind, look along the animal's flank, or over the
        // keeper's shoulder at a perched bird. Pick the shorter arc
        // only from the original orbit so manual drags never switch sides.
        let (profile, back, down) = match kind {
            CAT => (-1.394, 0.151, 0.068),
            DOG => (-1.244, 0.347, 0.178),
            GOAT => (-1.18, 0.245, 0.197),
            _ => (2.18, 0., 0.),
        };
        let arc = |bearing| crate::locomotion::within_a_turn(face + bearing * side - orbit[0]);
        let (forward, across) = (arc(angle), arc(profile));
        let lateral = across.abs() < forward.abs();
        // In profile, centre the animal from nose to tail and make
        // room at the bottom of the frame for all four feet.
        let (x, y, pitch, height, width) = if lateral && hand.is_some() {
            (x - back, y - down, pitch - 0.073, h * 1.14, w * 1.25)
        } else {
            (x, y, pitch, h, w)
        };
        Self {
            target: owner + front * x + right * (side * z) + Vector3::Y * y,
            amount,
            turn: if lateral { across } else { forward },
            pitch,
            height,
            width,
            orbit,
        }
    }

    pub fn target(self, player: Vector3) -> Vector3 {
        player.lerp(self.target, self.amount)
    }

    /// The controls keep their original orbit. Use the shortest arc and
    /// change magnification by a constant ratio per unit of eased time.
    pub fn view(
        self,
        aspect: f64,
        fov: f64,
        [yaw, pitch, distance]: [f64; 3],
        [_, tilt, zoom]: [f64; 3],
    ) -> [f64; 3] {
        let [_, beta, radius] = self.orbit;
        let span = self.height.max(self.width / aspect.max(0.37));
        let range = span / (2. * (0.5 * fov).tan());
        let aimed = (self.pitch + tilt + beta - std::f64::consts::FRAC_PI_2).clamp(0.08, 1.54);
        let cropped = range * (zoom / radius.max(0.1)).clamp(0.65, 3.);
        [
            yaw + self.turn * self.amount,
            pitch + (aimed - pitch) * self.amount,
            distance * (cropped / distance).powf(self.amount),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_greeting_frames_both_sides_and_manual_orbits_still_work() {
        use game_sim::mobpit::companion::{CAT, DOG, GOAT, OWL};
        use std::f64::consts::FRAC_PI_2;
        for kind in [DOG, CAT, GOAT, OWL] {
            for face in [0., 1.13, 3.09, -2.974_f64] {
                for sign in [-1., 1.] {
                    let hand = Vector3::new(face.sin(), 0., face.cos()) * sign;
                    let origin = [-2., 1.37, 3.25];
                    let shot = Pair::new(
                        Vector3::ZERO,
                        face,
                        kind,
                        (kind != OWL).then_some(hand),
                        1.,
                        1.,
                        origin,
                    );
                    let orbit = [FRAC_PI_2 + origin[0], FRAC_PI_2 - origin[1], origin[2]];
                    let [yaw, pitch, d] = shot.view(1.78, 0.93, orbit, orbit);
                    let landscape = shot.view(1.78, 0.8, orbit, orbit);
                    let narrow = shot.view(0.54, 0.93, orbit, orbit);
                    let shoulder = if kind == OWL { hand * sign } else { hand };
                    assert!(shot.target.dot(shoulder) > 0.);
                    assert!(pitch > 0. && d > 1. && landscape[2] > d && narrow[2] > d);
                    let input = [orbit[0] + 0.3, orbit[1], orbit[2] * 1.2];
                    let manual = shot.view(1.78, 0.93, input, input);
                    assert!((manual[0] - yaw - 0.3).abs() < 1e-6);
                    assert!((manual[2] - 1.2 * d).abs() < 1e-6);
                }
            }
        }
    }

    #[test]
    fn a_greeting_starts_on_the_player_boom_and_takes_the_short_arc() {
        use game_sim::mobpit::companion::{CAT, DOG, GOAT, HAWK, OWL};
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        let target = Vector3::Y * 0.75;
        for kind in [CAT, DOG, GOAT, HAWK, OWL] {
            for i in -36..=36 {
                // Include accumulated full turns and a terrain-adjusted player boom.
                let alpha = 2. * TAU + f64::from(i) * PI / 36.;
                let input = [alpha + FRAC_PI_2, 0.5, 12.8];
                let nominal = [input[0], 0.42, 8.5];
                let start = [alpha, FRAC_PI_2 - 0.5, 12.8];
                let hand = (kind >= DOG).then_some(Vector3::Z);
                let shot = |t| Pair::new(Vector3::ZERO, 0., kind, hand, t, 1., start);
                let view = |t| shot(t).view(1.6, 0.93, nominal, input);
                assert_eq!(shot(0.).target(target), target);
                assert_eq!(view(0.), nominal);
                let [yaw, _, near] = view(1.);
                assert!((yaw - nominal[0]).abs() < 2.4);
                if i == 0 {
                    assert!(yaw > nominal[0]);
                }
                if i == 36 || i == -36 {
                    assert_eq!(yaw > nominal[0], hand.is_some());
                }
                let half = view(0.5);
                assert!((half[0] - 0.5 * (yaw + nominal[0])).abs() < 1e-8);
                assert!(near < half[2] && half[2] < nominal[2]);
            }
        }
    }

    #[test]
    fn zoom_tracks_the_face_and_cannot_crop_a_portrait_more_on_a_phone() {
        for (full, close) in [(1.96, 0.395), (0.89, 0.395), (1.05, 0.43)] {
            let pet = Portrait {
                center: Vector3::ZERO,
                face: Vector3::Y,
                full,
                close,
            };
            assert_eq!(pet.target(1.), pet.center);
            assert_eq!(pet.target(Portrait::CLOSE), pet.face);
            assert!((pet.distance(1., 1.5) - full).abs() < 1e-5);
            assert!((pet.distance(Portrait::CLOSE, 1.5) - close).abs() < 1e-5);
            let mut last = 0.;
            for i in 41..=250 {
                let radius = i as f64 * 0.01;
                let narrow = pet.distance(radius, 0.53);
                assert!(narrow > last);
                assert!(narrow >= pet.distance(radius, 1.6));
                last = narrow;
            }
        }
        assert_eq!(Portrait::owner(3.05 / 2.85), 0.);
        assert_eq!(Portrait::owner(6.5 / 6.), 0.);
        assert_eq!(Portrait::owner(1.6), 1.);
    }
}
