//! Sculpted companions. +X forward, +Y up, +Z right. Each species has its
//! own rest skeleton. The mesh builder and foot solver share the same pivots.
mod coat;
mod feet;
mod gait;
mod head;
mod mesh;

#[cfg(target_arch = "wasm32")]
pub(crate) use gait::{Motion, Stride};
use game_sim::mobpit::companion::{CAT, DOG, GOAT};
#[cfg(target_arch = "wasm32")]
pub(crate) use mesh::Animal;

#[derive(Clone, Copy)]
pub(crate) struct Breed(pub u8);

impl Breed {
    /// Model units to metres. The cat has shorter limbs as well as a smaller body.
    pub fn scale(self) -> f32 {
        match self.0 {
            CAT => 0.61,
            GOAT => 1.11,
            _ => 1.04,
        }
    }

    /// Shoulder or hip, elbow or stifle, carpus or hock, and planted pad.
    fn leg(self, hind: bool) -> [[f32; 2]; 4] {
        match (self.0, hind) {
            (CAT, false) => [[0.21, 0.422], [0.187, 0.265], [0.223, 0.12], [0.245, 0.045]],
            (CAT, true) => [
                [-0.23, 0.43],
                [-0.178, 0.278],
                [-0.295, 0.136],
                [-0.267, 0.045],
            ],
            (GOAT, false) => [
                [0.229, 0.565],
                [0.205, 0.373],
                [0.244, 0.164],
                [0.255, 0.054],
            ],
            (GOAT, true) => [
                [-0.25, 0.562],
                [-0.205, 0.368],
                [-0.324, 0.193],
                [-0.303, 0.054],
            ],
            (_, false) => [
                [0.236, 0.51],
                [0.202, 0.335],
                [0.248, 0.134],
                [0.266, 0.049],
            ],
            (_, true) => [
                [-0.241, 0.488],
                [-0.186, 0.319],
                [-0.319, 0.157],
                [-0.3, 0.049],
            ],
        }
    }
}
