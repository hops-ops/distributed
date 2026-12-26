//! CPU shadow of WeedsJS' multi-actor capsule/contact controller. Geometry
//! shaders can consume a snapshot without storing one state per blade.
use super::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Actor {
    pub id: u64,
    pub position: Vec3,
    pub radius: f32,
    pub height: f32,
    pub up: Vec3,
    pub teleport: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub actor: Actor,
    pub trail: Vec3,
}
impl Contact {
    pub fn influence(&self, p: Vec3) -> f32 {
        let a = self.actor.position;
        let path = self.trail;
        let from = std::array::from_fn::<_, 3, _>(|i| a[i] - path[i]);
        let delta = std::array::from_fn::<_, 3, _>(|i| p[i] - from[i]);
        let denom = path.iter().map(|v| v * v).sum::<f32>().max(1e-6);
        let t = delta.iter().zip(path).map(|(d, v)| d * v).sum::<f32>() / denom;
        let t = t.clamp(0., 1.);
        let d = (0..3)
            .map(|i| (delta[i] - path[i] * t).powi(2))
            .sum::<f32>()
            .sqrt();
        1. - super::ramp(self.actor.radius * 0.6, self.actor.radius + 0.3, d)
    }
}
#[derive(Clone, Debug)]
pub struct ContactController {
    pub capacity: usize,
    pub recovery: f32,
    pub max_trail: f32,
    pub teleport_distance: f32,
    contacts: Vec<Contact>,
}
impl Default for ContactController {
    fn default() -> Self {
        Self {
            capacity: 4,
            recovery: 0.13,
            max_trail: 1.05,
            teleport_distance: 1.65,
            contacts: Vec::new(),
        }
    }
}
impl ContactController {
    pub fn contacts(&self) -> &[Contact] {
        &self.contacts
    }
    pub fn clear(&mut self) {
        self.contacts.clear();
    }
    pub fn advance(&mut self, seconds: f32, actors: &[Actor]) -> Result<(), &'static str> {
        if !seconds.is_finite()
            || seconds < 0.
            || self.capacity == 0
            || self.capacity > 4
            || actors.len() > self.capacity
        {
            return Err("invalid contact capacity or step");
        }
        let mut next = actors.to_vec();
        next.sort_by_key(|a| a.id);
        if next.windows(2).any(|p| p[0].id == p[1].id) {
            return Err("duplicate contact id");
        }
        if next.iter().any(|a| {
            a.radius <= 0.
                || a.height < a.radius * 2.
                || !a.radius.is_finite()
                || !a.height.is_finite()
                || a.position.iter().chain(a.up.iter()).any(|v| !v.is_finite())
                || a.up.iter().map(|v| v * v).sum::<f32>() <= 0.
        }) {
            return Err("invalid actor capsule");
        }
        let mut contacts = Vec::with_capacity(next.len());
        for actor in next {
            let mut trail = [0.; 3];
            if let Some(prev) = self.contacts.iter().find(|p| p.actor.id == actor.id) {
                let delta =
                    std::array::from_fn::<_, 3, _>(|i| actor.position[i] - prev.actor.position[i]);
                let step = delta.iter().map(|v| v * v).sum::<f32>().sqrt();
                if !actor.teleport && step <= self.teleport_distance && seconds <= 0.16 {
                    let k = if self.recovery > 0. {
                        seconds / self.recovery
                    } else {
                        0.
                    };
                    let loss = 1. - (-k).exp();
                    let carry = if k > 0. { loss / k } else { 1. };
                    trail = std::array::from_fn(|i| prev.trail[i] * (1. - loss) + delta[i] * carry);
                    let mut length = trail.iter().map(|v| v * v).sum::<f32>().sqrt();
                    if length < step {
                        trail = delta;
                        length = step;
                    }
                    if length > self.max_trail && length > 0. {
                        let cap = self.max_trail.max(step) / length;
                        trail = trail.map(|v| v * cap);
                    }
                }
            }
            contacts.push(Contact { actor, trail });
        }
        self.contacts = contacts;
        Ok(())
    }
}
