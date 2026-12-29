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

#[cfg(test)]
mod tests {
    use super::*;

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
