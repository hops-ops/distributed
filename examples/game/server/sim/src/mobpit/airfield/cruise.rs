//! Optional cruise director for the long channel crossing. This runs in
//! the cockpit, before sending a command. The server receives ordinary
//! stick, throttle and pedal positions and never accepts waypoints or poses.
use super::*;

fn axis(x: f32) -> i8 {
    (127. * x.clamp(-1., 1.)).round() as i8
}

/// The fourth chart coordinate is the signed half length of a runway.
/// Hand over before final and leave control of the landing to the pilot.
pub fn cruise(seed: u32, s: PitState, p: Pilot, site: [f32; 4]) -> Option<PitInput> {
    let [east, north, elevation, strip] = site;
    let rotor = kind(p.slot) == Kind::Helicopter;
    let dx = east - s.x;
    let dy = north - s.y;
    let range = dx.hypot(dy);
    let remaining = if rotor { range } else { dx.abs() - strip };
    let release = if rotor { 210. } else { 510. };
    if p.phase != Phase::Running
        || s.grounded()
        || p.systems.cut
        || p.systems.damage > 0
        || p.systems.stall > 32
        || p.surfaces.is_some()
        || returning(s, p)
        || remaining <= release
        || !rotor && strip <= 0.
        || !in_chart(east, north)
    {
        return None;
    }

    // Point a fixed-wing aircraft at the extended centreline first.
    // Reduce the look-ahead as we capture it. Use wind-corrected groundspeed
    // for tracking and indicated speed to trim the pitch and bank.
    let wind = Wind::sample(s);
    let air = wind.indicated(kind(p.slot), s.vx, s.vy, p.yaw);
    let track = if rotor {
        dy.atan2(dx)
    } else {
        let lead = (remaining - 1300.).max(260.).max(990. - remaining);
        dy.atan2(dx.signum() * lead)
    };
    let (sin, cos) = direction(track);
    let correction = if rotor {
        // Sideways drift is damped by the cyclic stabiliser.
        (sin * s.vx - cos * s.vy) / speed(s).max(12.) * 0.39
    } else {
        // Leave the pilot crabbing into the mean wind on final, not
        // fighting the last instantaneous gust at the point of handover.
        let front = ((920. - remaining) / 280.).clamp(0., 1.);
        let mut side = (wind.east * sin - wind.north * cos) * (1. - front);
        if front > 0. {
            let descent = ((s.z - elevation) * 2.18 - 30.).clamp(48., 290.);
            for step in 1..=12 {
                let fraction = (step as f32 - 0.5) / 12.;
                let distance = (remaining + 120.) * fraction;
                let sample = Wind::at(
                    s.x + cos * distance,
                    s.y + sin * distance,
                    // A pilot holds altitude until the descent cue.
                    // Sampling a continuous glide here underestimates
                    // crosswind over the high part of the approach.
                    s.z - ((distance - remaining + descent) / (descent + 120.)).max(0.)
                        * (s.z - elevation),
                );
                side += (sample.east * sin - sample.north * cos) * front / 12.;
            }
        }
        side / air.max(16.)
    };
    let error = wrap(wrap(track - p.yaw) + correction.clamp(-0.28, 0.28));

    // Level out before releasing the controls. Sample along the actual
    // velocity so the aircraft also clears terrain on the outside of turns.
    let (height, slope) = if rotor { (46., 0.19) } else { (78., 0.12) };
    let mut target = (elevation + height + slope * (remaining - release - 120.).max(0.)).min(290.);
    for second in 0..=12 {
        let t = second as f32;
        let ground = islands::terrain(seed, s.x + s.vx * t, s.y + s.vy * t);
        target = target.max(ground + 44. - t * 2.);
    }
    let climb = (target - s.z) * 0.55;
    let mut input = PitInput::default();
    if rotor {
        input.my = axis((1. - error.abs() * 0.57).clamp(0.15, 1.));
        input.yaw = (error * 1.34 - p.turn * 0.20).clamp(-0.80, 0.80);
        input.pitch = (climb / if climb > 0. { 9.6 } else { 6.5 }).clamp(-1., 1.);
    } else {
        let bank = (error * 1.65 - p.turn * 0.54).clamp(-0.84, 0.84);
        input.mx = axis(-bank - wind.up * 0.019);
        // Coordinated bank eats lift. Add back induced angle of attack.
        let trim = 9.81 * (direction(p.bank).1.recip() - 1.) / 62.;
        let vertical = climb.clamp(-10., (air - 18.).clamp(0., 13.));
        input.pitch = ((vertical / air.max(16.) + trim) / 0.47).clamp(-0.66, 0.66);
        // Even during a climbing turn stay inside the assisted part
        // of the stick gate. Only the pilot flies aerobatics.
        let radius = (f32::from(input.mx) / 127.).hypot(input.pitch);
        if radius > 0.90 {
            input.mx = axis(f32::from(input.mx) / 127. * 0.90 / radius);
            input.pitch *= 0.90 / radius;
        }
        let power = 0.66 + 0.34 * ((remaining - 780.) / 680.).clamp(0., 1.);
        input.my = axis((power - f32::from(p.power) / f32::from(FULL)) * 12.);
    }
    Some(input)
}
