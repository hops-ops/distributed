//! Contact probes follow the actual tips as well as the fuselage. A
//! glancing strike can cost an engine without ending control of the flight.
use super::*;

mod shape;

fn wreck(s: &mut PitState, p: &mut Pilot) {
    p.phase = Phase::Wreck;
    p.surfaces = None;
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
        || !in_chart(x, y)
    {
        s.vx = 0.;
        s.vy = 0.;
    } else {
        s.x = x;
        s.y = y;
    }
    let bed = islands::wreck_surface(seed, s.x, s.y);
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
        p.bank = wrap(p.bank + 0.017);
        p.pitch = (p.pitch - 0.013).max(-FRAC_PI_2);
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
    let frame = shape::Frame::new(s, p);
    let mut terrain_at = islands::patch(seed);
    let probes: &[[f32; 3]] = if rotorcraft {
        &[
            [0., 0., 0.65],
            [1.8, 0., 1.],
            [-3.5, 0., 1.45],
            [-5.5, 0., 1.35],
            [-6.47, 0.26, 1.21],
        ]
    } else {
        &[
            [0., 0., 0.75],
            [2.15, 0., 0.95],
            [-3.9, 0., 1.1],
            [0.1, 2.54, 2.26],
            [0.1, -2.54, 2.26],
            [0.1, 5.17, 2.35],
            [0.1, -5.17, 2.35],
        ]
    };
    for &[f, r, h] in probes {
        let [x, y, z] = frame.point(f, r, h);
        let terrain = terrain_at(x, y);
        // At the centre, the skids or wheels reach a roof before the
        // belly does. Keep the higher fuselage probe for rolling terrain.
        let base = if f == 0. && r == 0. { s.z } else { z };
        let strike = p.surfaces.is_some() && terrain.max(islands::SEA) > z + 0.04;
        let collision = strike
            || islands::solid(seed, x, y, base, 0.8)
            || stands.iter().any(|v| v.slot != p.slot && v.blocks(x, y, z))
            || terrain > z + 0.28;
        if !collision && in_chart(x, y) {
            continue;
        }
        let v = speed(*s);
        // A wingtip can deflect past a tree. Keep the primary probes
        // active, so a following hit on the fuselage still ends the flight.
        if !rotorcraft && !strike && r != 0. && !s.grounded() && v > 7. && v < 51. && terrain < s.z
        {
            if p.systems.impact == 0 {
                damage(p, 0.36 + v * 0.009);
                p.turn += r.signum() * 0.48;
                p.bank = wrap(p.bank - r.signum() * 0.14);
                s.vx *= 0.76;
                s.vy *= 0.76;
            }
            continue;
        }
        *s = previous;
        // Only a powered helicopter can lift clear after an airborne
        // hull strike arrests its forward speed. Repeatedly cancelling
        // gravity here would leave a stalled plane or dead turbine stuck.
        let can_pull_away = s.grounded() || (rotorcraft && !p.systems.cut);
        if strike || !can_pull_away || v > 12. || s.vz < -6. {
            wreck(s, p);
        } else {
            if v > 5. || s.vz < -3.8 {
                damage(p, 0.6);
            }
            s.vx = 0.;
            s.vy = 0.;
            s.vz = 0.;
            // A running helicopter needs collective to support its
            // weight and pull away. Cutting it on each contact traps
            // the skids against the obstacle before lift can build.
            if !rotorcraft {
                p.power = 0;
            }
        }
        return;
    }
    if rotorcraft && p.rpm > 24 && frame.rotor(seed, stands, p.slot, &mut terrain_at) {
        // Even in a hover the tip carries energy. The pilot keeps the
        // controls for the forced landing. Lose rotor energy once per
        // strike, without freezing a damaged aircraft above the ground.
        if speed(*s) > 18. || s.vz < -6. {
            wreck(s, p);
            return;
        }
        if p.systems.impact == 0 && p.systems.damage == 0 {
            damage(p, 0.61);
            p.rpm = p.rpm.saturating_sub(36);
            s.vx *= 0.62;
            s.vy *= 0.62;
        }
    }
    let ground = terrain_at(s.x, s.y);
    if s.z <= ground.max(islands::SEA) + 0.001 && s.vz <= 0.01 {
        s.z = ground.max(islands::SEA);
        let speed = speed(*s);
        if ground <= islands::SEA + 0.08
            || s.vz < -9.5
            || p.bank.abs() > 0.55
            || (rotorcraft && speed > 14.)
            || (!rotorcraft && !(-0.36..=0.55).contains(&p.pitch))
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
        p.surfaces = None;
        p.bank *= 0.67;
        if rotorcraft {
            p.pitch *= 0.67;
        }
    } else {
        s.air = 1;
    }
}
