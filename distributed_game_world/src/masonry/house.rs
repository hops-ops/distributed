//! A house of studs: two by sixes in its outer walls, plywood outside, wool
//! between them and plasterboard inside.
use super::{Frame, Material, Plan, Seat};

/// Length and depth (m).
pub const SIZE: [f32; 2] = [7.2, 4.8];
pub const EAVES: f32 = 0.4;
pub const DEPTH: f32 = 0.3;

pub fn house(_key: u32, on: Frame) -> Plan {
    let mut plan = Plan::new(on);
    let [long, deep] = SIZE.map(|v| (v * 1e3) as i16);
    let mut add = |at, size, material| plan.seats.push(Seat::new(at, size, material));
    for x in (0..long).step_by(2400) {
        for y in (0..deep).step_by(2400) {
            add([x, y, 0], [2400, 2400, 400], Material::Concrete);
        }
    }
    // The wall at the back.
    let y = deep - 140;
    for x in (0..long).step_by(2400) {
        add([x, y, 400], [2400, 140, 38], Material::Pine);
        for i in 0..6 {
            add([x + 400 * i, y, 438], [38, 140, 2324], Material::Pine);
            add(
                [x + 400 * i + 38, y, 438],
                [362, 140, 2324],
                Material::Glasswool,
            );
        }
        add([x, y, 2762], [2400, 140, 38], Material::Pine);
        for i in 0..2 {
            add(
                [x + 1200 * i, y - 13, 400],
                [1200, 13, 2400],
                Material::Plasterboard,
            );
        }
    }
    plan
}
