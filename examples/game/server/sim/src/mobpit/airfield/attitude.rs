//! Aircraft body axes in the room's east, north, up coordinates. The
//! network stores angles, but neither steering nor collision detection
//! needs to divide by the horizontal component of the nose.
use super::{direction, Pilot};

#[derive(Clone, Copy)]
pub(super) struct Axes {
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
}

impl Axes {
    pub fn new(p: &Pilot) -> Self {
        let (sy, cy) = direction(p.yaw);
        let (sp, cp) = direction(p.pitch);
        let (sb, cb) = direction(p.bank);
        Self {
            forward: [cy * cp, sy * cp, sp],
            right: [sy * cb + cy * sp * sb, -cy * cb + sy * sp * sb, -cp * sb],
            up: [sy * sb - cy * sp * cb, -cy * sb - sy * sp * cb, cp * cb],
        }
    }

    /// Rotate about the moving axes. Split the outer rotations equally
    /// so a simultaneous roll and pull has no preferred order.
    pub fn rotate(&mut self, roll: f32, pull: f32, rudder: f32) {
        fn pair(a: &mut [f32; 3], b: &mut [f32; 3], (sin, cos): (f32, f32)) {
            for i in 0..3 {
                (a[i], b[i]) = (cos * a[i] + sin * b[i], cos * b[i] - sin * a[i]);
            }
        }
        let roll = direction(-0.5 * roll);
        let yaw = direction(-0.5 * rudder);
        pair(&mut self.right, &mut self.up, roll);
        pair(&mut self.forward, &mut self.right, yaw);
        pair(&mut self.forward, &mut self.up, direction(pull));
        pair(&mut self.forward, &mut self.right, yaw);
        pair(&mut self.right, &mut self.up, roll);
    }

    pub fn store(self, p: &mut Pilot) {
        let [x, y, z] = self.forward;
        let flat = (x * x + y * y).sqrt();
        p.pitch = libm::atan2f(z, flat);
        // Heading is ambiguous at the pole. Keep the last meridian there
        // and measure roll against its right vector. As the nose comes over
        // the top, the half turns in heading and bank cancel one another.
        if flat > 0.0001 {
            p.yaw = libm::atan2f(y, x);
        }
        let (sy, cy) = direction(p.yaw);
        let lateral = |v: [f32; 3]| sy * v[0] - cy * v[1];
        p.bank = libm::atan2f(lateral(self.up), lateral(self.right));
    }
}
