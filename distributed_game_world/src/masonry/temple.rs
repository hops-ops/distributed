//! A temple: marble columns on three steps, and what lies on them.
use super::{Form, Frame, Material, Plan, Seat, DRUM};

/// Length and depth (m).
pub const SIZE: [f32; 2] = [10.8, 7.2];
pub const EAVES: f32 = 0.2;
pub const DEPTH: f32 = 0.4;

pub fn temple(_key: u32, on: Frame) -> Plan {
    let mut plan = Plan::new(on);
    let [long, deep] = SIZE.map(|v| (v * 1e3) as i16);
    let mut add = |at, size, form| {
        let seat = Seat::new(at, size, Material::Marble);
        plan.seats.push(seat.form(form));
    };
    for x in (0..long).step_by(1200) {
        for y in (0..deep).step_by(1200) {
            add([x, y, 0], [1200, 1200, 600], Form::Block);
        }
    }
    let round = Form::Round {
        profile: &DRUM,
        flutes: 20,
    };
    for x in (0..5).map(|i| 200 + 2400 * i) {
        for z in 0..4 {
            add([x, 200, 600 + 900 * z], [800, 800, 900], round);
        }
        add([x - 100, 100, 4200], [1000, 1000, 300], Form::Block);
    }
    for i in 0..4 {
        add([600 + 2400 * i, 150, 4500], [2400, 900, 600], Form::Block);
    }
    plan
}
