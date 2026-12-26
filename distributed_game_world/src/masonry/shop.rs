//! A house of brick.
use super::{Frame, Material, Plan, Seat};

/// Length and depth (m).
pub const SIZE: [f32; 2] = [9., 6.75];
pub const EAVES: f32 = 0.2;
pub const DEPTH: f32 = 0.45;

/// Format of a brick with its joints (mm).
const BRICK: [i16; 3] = [225, 112, 75];

pub fn shop(_key: u32, on: Frame) -> Plan {
    let mut plan = Plan::new(on);
    let [l, w, h] = BRICK;
    let long = (SIZE[0] * 1e3) as i16;
    for i in 0..long / (3 * l) {
        let size = [3 * l, 2 * w + 1, 6 * h];
        let seat = Seat::new([i * 3 * l, 0, 0], size, Material::Concrete);
        plan.seats.push(seat);
    }
    // Stretchers, with a row of headers now and then.
    for row in 0..32 {
        let z = (6 + row) * h;
        let mut add = |x: i16, y, size: [i16; 2]| {
            let from = x.max(0);
            let size = [(x + size[0]).min(long) - from, size[1], h];
            plan.seats
                .push(Seat::new([from, y, z], size, Material::Brick).paint((row % 6 == 5) as u8));
        };
        if row % 6 == 5 {
            (0..=long / w).for_each(|i| {
                if i * w < long {
                    add(i * w, 0, [w, 2 * w + 1]);
                }
            });
            continue;
        }
        for leaf in 0..2 {
            let shift = (row + leaf) % 2 * w;
            let mut x = -shift;
            while x < long {
                add(x, leaf * (w + 1), [l, w]);
                x += l;
            }
        }
    }
    plan
}
