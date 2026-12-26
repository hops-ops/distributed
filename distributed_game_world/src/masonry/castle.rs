//! A castle: walls of big stones around a yard.
use super::{Frame, Material, Plan, Seat};

/// Length and depth (m).
pub const SIZE: [f32; 2] = [26., 26.];
pub const DEPTH: f32 = 1.;

pub fn castle(_key: u32, on: Frame) -> Plan {
    let mut plan = Plan::new(on);
    let long = (SIZE[0] * 1e3) as i16;
    for row in 0..8 {
        for face in 0..2 {
            let mut x = -(row + face) % 2 * 500;
            while x < long {
                let from = x.max(0);
                let size = [(x + 1000).min(long) - from, 600, 500];
                let at = [from, face * 600, row * 500];
                plan.seats.push(Seat::new(at, size, Material::Limestone));
                x += 1000;
            }
        }
    }
    plan
}
