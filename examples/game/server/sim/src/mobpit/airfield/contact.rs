//! Contact probes follow the actual tips as well as the fuselage. A
//! glancing strike can cost an engine without ending control of the flight.
use super::*;

fn wreck(s: &mut PitState, p: &mut Pilot) {
    p.phase = Phase::Wreck;
    p.ticks = 0;
    p.power = 0;
    p.systems.cut = true;
    p.systems.impact = FULL;
    p.systems.damage = FULL;
    s.vx *= 0.24;
    s.vy *= 0.24;
    s.vz = s.vz.clamp(-6., 0.);
}

/// Let a wreck drop and skid to rest during recovery. A tree or a wall
/// can never leave an aircraft hanging in the sky for the rescue timer.
pub(super) fn settle(seed: u32, stands: &[Stand], s: &mut PitState, p: &mut Pilot) {
    p.rpm = p.rpm.saturating_sub(4);
    p.systems.drive = p.systems.drive.saturating_sub(11);
    p.systems.impact = p.systems.impact.saturating_sub(3);
    let x = s.x + s.vx * DT;
    let y = s.y + s.vy * DT;
    if islands::solid(seed, x, y, s.z, 0.9)
        || stands
            .iter()
            .any(|v| v.slot != p.slot && v.blocks(x, y, s.z))
        || x.abs() > LIMIT
        || y.abs() > LIMIT
    {
        s.vx = 0.;
        s.vy = 0.;
    } else {
        s.x = x;
        s.y = y;
    }
    let bed = islands::terrain(seed, s.x, s.y).max(islands::SEA);
    s.vz -= 9.81 * DT;
    s.z += s.vz * DT;
    if s.z < bed {
        s.z = bed;
        s.air = 0;
        s.vz = 0.;
        s.vx *= 0.91;
        s.vy *= 0.91;
        p.pitch += (-0.119 - p.pitch) * 0.16;
        p.bank += (0.23 * p.bank.signum() - p.bank) * 0.16;
    } else {
        s.air = 1;
        p.bank += 0.017;
        p.pitch -= 0.013;
    }
}

fn damage(p: &mut Pilot, severity: f32) {
    let hit = (severity * f32::from(FULL)).round() as u8;
    p.systems.damage = p.systems.damage.saturating_add(hit).min(FULL);
    p.systems.impact = p.systems.impact.max(hit);
    p.systems.cut = true;
}

pub(super) fn contact(
    seed: u32,
    stands: &[Stand],
    previous: PitState,
    s: &mut PitState,
    p: &mut Pilot,
) {
    let rotorcraft = kind(p.slot) == Kind::Helicopter;
    let (sin, cos) = direction(p.yaw);
    let probes = if rotorcraft {
        [
            [0., 0., 0.65],
            [1.8, 0., 1.],
            [-5.5, 0., 1.35],
            [0., 4.6, 2.9],
            [0., -4.6, 2.9],
        ]
    } else {
        [
            [0., 0., 0.75],
            [2.15, 0., 0.95],
            [-3.9, 0., 1.1],
            [0., 5., 2.25],
            [0., -5., 2.25],
        ]
    };
    for [f, r, h] in probes {
        let x = s.x + f * cos + r * sin;
        let y = s.y + f * sin - r * cos;
        let z = s.z + h + f * p.pitch - r * p.bank;
        let terrain = islands::terrain(seed, x, y);
        let collision = islands::solid(seed, x, y, z, 0.8)
            || stands.iter().any(|v| v.slot != p.slot && v.blocks(x, y, z))
            || terrain > z + 0.28;
        if !collision && x.abs() <= LIMIT && y.abs() <= LIMIT {
            continue;
        }
        let v = speed(*s);
        // A wingtip can deflect past a tree. Keep the primary probes
        // active, so a following hit on the fuselage still ends the flight.
        if r != 0. && !s.grounded() && v > 7. && v < 51. && terrain < s.z {
            if p.systems.impact == 0 {
                damage(p, 0.36 + v * 0.009);
                p.turn += r.signum() * 0.48;
                p.bank -= r.signum() * 0.14;
                s.vx *= 0.76;
                s.vy *= 0.76;
            }
            continue;
        }
        *s = previous;
        if v > 12. || s.vz < -6. {
            wreck(s, p);
        } else {
            if v > 5. || s.vz < -3.8 {
                damage(p, 0.6);
            }
            s.vx = 0.;
            s.vy = 0.;
            s.vz = 0.;
            p.power = 0;
        }
        return;
    }
    let ground = islands::terrain(seed, s.x, s.y);
    if s.z <= ground.max(islands::SEA) + 0.001 && s.vz <= 0.01 {
        s.z = ground.max(islands::SEA);
        let speed = speed(*s);
        if ground <= islands::SEA + 0.08
            || s.vz < -9.5
            || p.bank.abs() > 0.55
            || (rotorcraft && speed > 14.)
            || (!rotorcraft && p.pitch < -0.36)
        {
            wreck(s, p);
            return;
        }
        if !previous.grounded() {
            let descent = (-s.vz).max(0.);
            p.systems.impact = (descent * 33.).min(f32::from(FULL)) as u8;
            if descent > 4.5 || p.bank.abs() > 0.34 || (rotorcraft && speed > 8.) {
                damage(p, 0.36 + descent * 0.071);
                s.vx *= 0.82;
                s.vy *= 0.82;
            }
        }
        s.vz = 0.;
        s.air = 0;
        p.bank *= 0.67;
        if rotorcraft {
            p.pitch *= 0.67;
        }
    } else {
        s.air = 1;
    }
}
