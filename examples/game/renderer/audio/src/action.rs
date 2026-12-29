//! Seconds from the report, shared by the view model and sound guest.
//! Each stroke travels out, pauses at the stop, then returns home.
#[derive(Clone, Copy)]
pub struct Stroke {
    pub travel: [f32; 4],
    pub eject: f32,
}

pub const BOLT_LIFT: [f32; 4] = [0.10, 0.22, 0.80, 0.94];

pub fn manual(slot: u8) -> Option<Stroke> {
    match slot {
        3 => Some(Stroke {
            travel: [0.16, 0.40, 0.55, 0.81],
            eject: 0.37,
        }),
        5 => Some(Stroke {
            travel: [0.12, 0.27, 0.33, 0.48],
            eject: 0.25,
        }),
        _ => None,
    }
}
