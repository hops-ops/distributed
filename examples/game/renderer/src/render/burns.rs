//! Where a laser burnt something lately. A bounded ring of marks in world
//! coordinates; the shader of the pieces chars whatever is there, also the
//! inside of the hole and what is behind it.
use super::*;
use std::collections::VecDeque;

pub(super) const BURNS: usize = 24;
/// Seconds until one is gone.
const LIFE: f32 = 120.;

#[derive(Default)]
pub(super) struct Burns(VecDeque<(Vector3, f32)>);

impl Burns {
    /// Mark a place in the frame of the scene, from its `origin` on.
    pub fn mark(&mut self, at: Vector3) {
        if self.0.len() == BURNS {
            self.0.pop_front();
        }
        self.0.push_back((at, 0.));
    }

    pub fn advance(&mut self, dt: f32) {
        self.0.iter_mut().for_each(|burn| burn.1 += dt);
        while self.0.front().is_some_and(|burn| burn.1 >= LIFE) {
            self.0.pop_front();
        }
    }

    /// Where each is and one more than how old it is (s). The latest one comes
    /// first, and 0 after the last.
    pub fn uniforms(&self, origin: Vector3) -> impl Iterator<Item = [f32; 4]> + '_ {
        let burns = self.0.iter().rev().map(move |&(at, age)| {
            let [x, y, z] = (at - origin).to_array().map(|v| v as f32);
            [x, y, z, 1. + age]
        });
        burns.chain(std::iter::repeat([0.; 4])).take(BURNS)
    }
}
