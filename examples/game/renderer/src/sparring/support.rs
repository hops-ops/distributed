//! Pin the lower end of a shoe while it bears weight. Track the same
//! material point through heel/toe changes, even on a rotating ankle.
use super::{smooth, Body, Pose, Q, V};
use crate::locomotion::bend;

#[derive(Clone, Copy)]
pub(super) struct Pin {
    at: V,
    local: V,
    ticks: u8,
}

impl Pin {
    fn strength(self, current: V) -> f64 {
        let lift = smooth((current.y - 0.012) / 0.047);
        let step = smooth((current.distance(self.at) - 0.042) / 0.085);
        (1. - lift.max(step)) * smooth(f64::from(self.ticks) / 3.)
    }
}

impl Body<'_> {
    pub(super) fn supports(&self, pose: &mut Pose, pins: &mut [Option<Pin>; 2], capture: bool) {
        let hips = self.rest + pose.frame.hips;
        for (i, (leg, slot)) in self.legs.iter().zip(pins).enumerate() {
            let k = 14 + 4 * i;
            let q = &mut pose.frame.q;
            let socket = hips + q[0] * leg.socket;
            let thigh = q[0] * q[k];
            let shin = thigh * q[k + 1];
            let shoe = shin * q[k + 2];
            let knee = socket + thigh * leg.thigh;
            let ankle = knee + shin * leg.shin;
            if capture {
                *slot = match *slot {
                    Some(pin) if pin.strength(ankle + shoe * pin.local) > 0. => Some(Pin {
                        ticks: pin.ticks.saturating_add(1),
                        ..pin
                    }),
                    _ if pose.soles[i].y < 0.016 => Some(Pin {
                        at: pose.soles[i].with_y(0.),
                        local: shoe.inverse() * (pose.soles[i] - ankle),
                        ticks: 1,
                    }),
                    _ => None,
                };
                continue;
            }
            let Some(pin) = *slot else { continue };
            let pivot = ankle + shoe * pin.local;
            let weight = pin.strength(pivot);
            if weight <= 0. {
                continue;
            }
            let target = ankle + (pin.at - pivot).with_y(-pose.soles[i].y) * weight;
            let (a, b) = bend(
                leg.thigh.length(),
                leg.shin.length(),
                target - socket,
                knee - socket,
            );
            let hip = Q::from_rotation_arc(thigh * leg.thigh.normalize(), a) * thigh;
            let calf = Q::from_rotation_arc(shin * leg.shin.normalize(), b) * shin;
            q[k] = q[0].inverse() * hip;
            q[k + 1] = hip.inverse() * calf;
            q[k + 2] = calf.inverse() * shoe;
            pose.soles[i] += socket + hip * leg.thigh + calf * leg.shin - ankle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_releases_on_lift_or_push_off() {
        let pin = Pin {
            at: V::ZERO,
            local: V::ZERO,
            ticks: 4,
        };
        assert_eq!(pin.strength(V::Z * 0.03), 1.);
        assert_eq!(pin.strength(V::Y * 0.06), 0.);
        assert_eq!(pin.strength(V::Z * 0.14), 0.);
    }
}
