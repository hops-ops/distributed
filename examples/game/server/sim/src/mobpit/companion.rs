//! Shared companion identifiers and the room's ground pose. The original
//! commands are stable, including 3 (cast) which is never a pet selection.
pub const HAWK: u8 = 1;
pub const OWL: u8 = 2;
pub const DOG: u8 = 3;
pub const CAT: u8 = 4;
pub const GOAT: u8 = 5;

pub const STRIKE: u8 = 1;
pub const STOOP: u8 = 2;
pub const MEND: u8 = 3;
pub const GUARD: u8 = 4;
pub const POUNCE: u8 = 5;
pub const CHARGE: u8 = 6;

pub const FLIGHT: u8 = 30;

/// A greeting uses the idle action's otherwise empty countdown. Four
/// room ticks per stamp leave four seconds for approach, contact and
/// release. An older client still sees an idle companion.
pub const GREETING: u8 = 30;
pub const GREETING_STEP: u8 = 4;
/// A declined request, distinct from ending an accepted greeting.
pub const GREETING_BLOCKED: u8 = 31;

pub fn greeting(status: u32) -> u8 {
    let clock = status as u8;
    if clock <= GREETING {
        clock
    } else {
        0
    }
}

/// The room found no reachable victim for an explicit offensive order.
pub const NO_TARGET: u32 = 1 << 15;

pub fn selection(order: u16) -> Option<u8> {
    match order {
        0..=2 => Some(order as u8),
        4..=6 => Some(order as u8 - 1),
        _ => None,
    }
}

/// Distance in metres from the animal's centre to the point of contact
/// of its jaw, extended forepaw or brow. Shared by the room's approach
/// and the impact marks in the renderer.
pub fn strike_reach(kind: u8) -> f32 {
    match kind {
        DOG => 0.76,
        CAT => 0.36,
        GOAT => 0.83,
        _ => 0.,
    }
}

/// The player update mask already uses all 32 slots. Keep two words for the
/// entire animation. The low byte of status remains the action clock, then
/// four cooldown bits, three guard bits, a failed targeting flag, heading,
/// speed and swimming. The
/// signed offset is relative to the owner through prediction and rebasing.
#[derive(Clone, Copy, Debug)]
pub struct GroundPose {
    pub offset: [f32; 3],
    pub yaw: f32,
    pub speed: f32,
    pub swimming: bool,
    pub guard: u8,
}

impl GroundPose {
    pub fn pack(self, clock: u8, cooldown: u8) -> (u32, u32) {
        let yaw = ((self.yaw / std::f32::consts::TAU).rem_euclid(1.) * 256.).round() as u16;
        let speed = ((self.speed * 5.).round() as u8).min(127) | (u8::from(self.swimming) << 7);
        let timers = cooldown.min(15) | (self.guard.min(7) << 4);
        let quant = |v: f32, scale: f32, bits: u32| {
            let half = 1i32 << (bits - 1);
            ((v * scale).round() as i32).clamp(-half, half - 1) as u32 & ((1 << bits) - 1)
        };
        let [x, y, z] = self.offset;
        let at = quant(x, 100., 11) | (quant(y, 100., 11) << 11) | (quant(z, 50., 10) << 22);
        (u32::from_le_bytes([clock, timers, yaw as u8, speed]), at)
    }

    pub fn unpack(status: u32, at: u32) -> Self {
        let [_, timers, yaw, speed] = status.to_le_bytes();
        let unpack = |end: u32, bits: u32| ((at << (32 - end)) as i32 >> (32 - bits)) as f32;
        Self {
            offset: [
                unpack(11, 11) * 0.01,
                unpack(22, 11) * 0.01,
                unpack(32, 10) * 0.02,
            ],
            yaw: f32::from(yaw) * (std::f32::consts::TAU / 256.),
            speed: f32::from(speed & 127) * 0.2,
            swimming: speed & 128 != 0,
            guard: (timers >> 4) & 7,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_keep_the_original_cast_and_reject_unknown_values() {
        assert_eq!(
            (0..=7).map(selection).collect::<Vec<_>>(),
            [
                Some(0),
                Some(HAWK),
                Some(OWL),
                None,
                Some(DOG),
                Some(CAT),
                Some(GOAT),
                None
            ]
        );
        assert_eq!(selection(u16::MAX), None);
    }

    #[test]
    fn independent_signed_components_and_yaw_wrap() {
        for (offset, wanted) in [
            ([0., 0., 0.], [0., 0., 0.]),
            ([-8.63, 6.18, -2.82], [-8.63, 6.18, -2.82]),
            ([20., -12., 10.3], [10.23, -10.24, 10.22]),
            ([-20., 12., -11.], [-10.24, 10.23, -10.24]),
        ] {
            let pose = GroundPose {
                offset,
                yaw: -0.006,
                speed: 8.8,
                swimming: true,
                guard: 4,
            };
            let (flight, at) = pose.pack(0xdf, 12);
            let unpacked = GroundPose::unpack(flight | NO_TARGET, at);
            assert_eq!(flight & 0xfff, 0xcdf);
            assert_eq!(unpacked.yaw, 0.);
            assert_eq!((unpacked.guard, unpacked.swimming), (4, true));
            assert!((pose.speed - unpacked.speed).abs() < 1e-5);
            for (a, b) in wanted.into_iter().zip(unpacked.offset) {
                assert!((a - b).abs() < 1e-5);
            }
        }
    }
}
