//! At flying speed the outer part of the stick travel commands angular
//! rates. Fly the wing through the vertical and back to the approach
//! envelope without resetting attitude, airspeed or the engine governor.
use super::*;

const ENTRY: f32 = 38.;
const STICK: f32 = 0.92;

pub(super) fn flying(
    s: &PitState,
    p: &Pilot,
    stick: [f32; 4],
    landing: bool,
    height: f32,
    wind: Wind,
) -> bool {
    if s.grounded() {
        return false;
    }
    if p.surfaces.is_some() {
        return true;
    }
    let [roll, _, _, pull] = stick;
    // Ordinary takeoff, flare and the cruise director stay inside the
    // assisted envelope. The pilot can roll low once clear of the tips.
    !landing
        && height > 5.5
        && p.systems.stall < 16
        && roll * roll + pull * pull > STICK * STICK
        && wind.airspeed(*p, [s.vx, s.vy, s.vz]) >= ENTRY
        && !returning(*s, *p)
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn deflect(previous: i8, demand: f32) -> i8 {
    // Short control travel gives an immediate response to a tap without
    // instantaneously reversing the full roll rate on the next command.
    let target = (7. * demand).round() as i8;
    previous + (target - previous).clamp(-2, 2)
}

fn controls(p: &mut Pilot, [aileron, elevator]: [f32; 2], inbound: bool) -> [f32; 3] {
    let [r, e] = p.surfaces.unwrap_or_default();
    let surfaces = if inbound {
        [0, 0]
    } else {
        [deflect(r, aileron), deflect(e, elevator)]
    };
    let [roll, pull] = surfaces.map(|v| f32::from(v) / 7.);
    p.surfaces = Some(surfaces);

    let inverted = p.bank.abs() > FRAC_PI_2 && !inbound;
    // Trim about the nearer horizon. Releasing the stick at the top
    // holds inverted flight. The elevator and rudder remain body-relative.
    let bank_error = if inverted {
        wrap(p.bank - p.bank.signum() * PI)
    } else {
        p.bank
    };
    let trim_roll = if roll == 0. {
        (-bank_error * 2.8).clamp(-1.95, 1.95) * (1. - 0.82 * pull.abs())
    } else {
        0.
    };
    [roll, pull, trim_roll]
}

/// Full aft or lateral cyclic under power, after a fast run. Forward
/// cyclic alone always commands translation, even at maximum speed.
pub(super) fn rotor_entry(p: &Pilot, stick: [f32; 4], forward: f32, height: f32) -> bool {
    let [lateral, cyclic, _, collective] = stick;
    p.surfaces.is_some()
        || (height > 46.
            && forward >= 18.
            && p.rpm >= 212
            && !p.systems.cut
            && collective > 0.72
            && cyclic < 0.44
            && (lateral * lateral + cyclic * cyclic > STICK * STICK))
}

pub(super) fn rotor(s: &mut PitState, p: &mut Pilot, stick: [f32; 4], wind: Wind) {
    let [lateral, cyclic, pedal, _] = stick;
    let rpm = ratio(p.rpm);
    let inbound = returning(*s, *p);
    let [roll, pull, trim_roll] = controls(p, [lateral, -cyclic], inbound);
    let pitch = if pull == 0. {
        (-p.pitch * 2.25).clamp(-1.2, 1.2) * direction(p.bank).1
    } else {
        pull * 1.66
    };
    p.turn += ((if inbound { 0. } else { pedal * 1.14 }) - p.turn) * 0.22;
    let mut axes = Axes::new(p);
    axes.rotate(
        (roll * 2.18 + trim_roll) * rpm * DT,
        pitch * rpm * DT,
        p.turn * rpm * DT,
    );
    axes.store(p);

    // The rotor pushes along the disc normal. Translation continues
    // through the flip, but the helicopter cannot hover upside down.
    let [x, y, z] = axes.up;
    let vx = s.vx - wind.east;
    let vy = s.vy - wind.north;
    let vz = s.vz - wind.up;
    let drag = 0.09 + 0.004 * (vx * vx + vy * vy).sqrt();
    let flow = (-(vx * x + vy * y + vz * z)).clamp(0., 22.);
    let lift = (21. * ratio(p.power) + flow * 0.28) * rpm * rpm;
    s.vx += (lift * x - drag * vx) * DT;
    s.vy += (lift * y - drag * vy) * DT;
    s.vz += (lift * z - 9.81 - vz * vz.abs() * 0.012) * DT;
    // Pushing out of a roll should return the helicopter to forward
    // flight even when the stick crosses centre between command ticks.
    let forward = cyclic > 0.44 && lateral.abs() < 0.72 && p.pitch.abs() < 0.53;
    let neutral = p.surfaces == Some([0, 0]) && p.pitch.abs() < 0.26;
    if (neutral || forward) && p.bank.abs() < 0.34 {
        p.surfaces = None;
    }
}

pub(super) fn fly(s: &mut PitState, p: &mut Pilot, stick: [f32; 4], thrust: f32, wind: Wind) {
    let [aileron, _, pedal, elevator] = stick;
    let inbound = returning(*s, *p);
    let velocity = [s.vx - wind.east, s.vy - wind.north, s.vz - wind.up];
    let speed = length(velocity);
    let air = wind.airspeed(*p, [s.vx, s.vy, s.vz]);
    let pressure = (air / LIFTOFF).clamp(0., 1.);
    let separated = ((STALL + 2. - air) / 5.).clamp(0., 1.);
    p.systems.stall = spool(p.systems.stall, (127. * separated) as u8, 17, 6);
    let stall = f32::from(p.systems.stall) / 127.;
    let authority = (0.28 + pressure * 0.72) * (1. - 0.42 * stall);
    let [roll, pull, trim_roll] = controls(p, [aileron, elevator], inbound);
    let mut axes = Axes::new(p);
    let (sin, cos) = direction(p.bank);
    let trim_pitch = if pull == 0. || stall > 0. {
        let glide = if p.systems.cut { 0.115 } else { 0. };
        (-(p.pitch + glide + 0.66 * stall) * 1.85).clamp(-1., 1.) * cos
    } else {
        0.
    };
    let yaw = if inbound { 0. } else { pedal * 0.43 };
    p.turn += (yaw - p.turn) * 0.27;
    let barrel = 1. - 0.27 * pull.abs();
    let roll_rate = (roll * 2.88 * barrel + trim_roll) * authority;
    let pitch_rate = (pull * 1.32 * (1. - stall) + trim_pitch) * authority;
    // Round off the climb before the ceiling. Limit only the component
    // increasing world elevation, including in knife-edge or inverted
    // flight. Rolling and diving remain available all the way up.
    let yaw_rate = p.turn * authority;
    let slope = (CEILING - 6. - s.z) / (1.22 * speed.max(10.));
    let limit = (slope - axes.forward[2]) * 2.35;
    let excess = (pitch_rate * cos + yaw_rate * sin - limit).max(0.);
    axes.rotate(
        roll_rate * DT,
        (pitch_rate - excess * cos) * DT,
        (yaw_rate - excess * sin) * DT,
    );
    axes.store(p);

    // Integrate energy along the actual 3D trajectory. Gravity spends
    // speed on the way up and pays it back on the dive. The lag between
    // the nose and flight path shrinks with dynamic pressure. Drag is
    // a cost of load and control travel, not the bank angle in radians.
    let load = pull * pull * 1.55 + roll * roll * 0.52 + sin * sin * 0.46;
    let drag = 0.0027 * speed * speed + 0.44 + load + 1.9 * ratio(p.systems.damage) + 2. * stall;
    let climb = 9.81 * velocity[2] / speed.max(1.);
    let next = (speed + (thrust - drag - climb) * DT).clamp(3., 86.);
    let follow = (0.12 + 0.13 * pressure) * (1. - 0.69 * stall);
    let mut path = std::array::from_fn(|i| {
        let axis = velocity[i] / speed.max(1.);
        axis + (axes.forward[i] - axis) * follow
    });
    // Side-on wings and separated flow cannot carry the full weight.
    path[2] -= (stall + 0.68 * sin * sin) * 9.81 * DT / speed.max(3.);
    let scale = next / length(path).max(0.01);
    s.vx = path[0] * scale + wind.east;
    s.vy = path[1] * scale + wind.north;
    s.vz = path[2] * scale + wind.up;
    if p.pitch.abs() < 0.002 && s.vz.abs() < 0.55 && p.surfaces == Some([0, 0]) && stall == 0. {
        s.vz = 0.;
    }
    // Return conventional trim only after the aircraft is upright,
    // settled and no longer demanding a rotation. Never at the midpoint
    // of a held loop or roll.
    if p.surfaces == Some([0, 0])
        && p.bank.abs() < 0.32
        && p.pitch.abs() < 0.19
        && s.vz.abs() < speed.max(10.) * 0.26
    {
        p.surfaces = None;
    }
}
