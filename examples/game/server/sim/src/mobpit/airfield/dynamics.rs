//! Assisted flight at the command clock (30 Hz). Controls request attitude,
//! never position. Airspeed, rotor authority, drag and weight decide whether
//! the vehicle will actually leave the surface.
use super::*;

mod aerobatics;

fn approach(a: f32, b: f32, rate: f32) -> f32 {
    a + (b - a).clamp(-rate * DT, rate * DT)
}

fn heading(p: &mut Pilot, rate: f32) {
    p.turn += (rate - p.turn) * 0.16;
    p.yaw = wrap(p.yaw + p.turn * DT);
}

fn spool(speed: u8, target: u8, up: u8, down: u8) -> u8 {
    speed
        .saturating_add(up)
        .min(target.max(speed.saturating_sub(down)))
}

fn ratio(speed: u8) -> f32 {
    f32::from(speed) / f32::from(FULL)
}

fn rotor(s: &mut PitState, p: &mut Pilot, stick: [f32; 4], height: f32, wind: Wind) {
    let [lateral, cyclic, pedal, collective] = stick;
    let (sin, cos) = direction(p.yaw);
    let forward = s.vx * cos + s.vy * sin;
    let air_forward = forward - wind.east * cos - wind.north * sin;
    let free = !s.grounded() && aerobatics::rotor_entry(p, stick, air_forward, height);
    let engine = &mut p.systems;
    engine.drive = if engine.cut {
        engine.drive.saturating_sub(8)
    } else {
        engine.drive.saturating_add(6).min(FULL)
    };
    let side = s.vx * sin - s.vy * cos;
    let flying = !s.grounded() || (collective > 0.05 && p.rpm > 211 && !engine.cut);
    let cyclic = if flying { cyclic } else { 0. };
    let lateral = if flying { lateral } else { 0. };
    let airspeed = wind.indicated(Kind::Helicopter, s.vx, s.vy, p.yaw);
    // Tilt back under braking. The stabiliser cancels wind drift at
    // hover but not in translational flight.
    let clearance = (0.28 + height * 0.6).min(1.);
    let pitch = -cyclic * 0.39 + (1. - cyclic.abs()) * (forward * 0.12).clamp(-0.33, 0.33);
    let bank = lateral * 0.42 - (1. - lateral.abs()) * (side * 0.14).clamp(-0.35, 0.35);
    let authority = ratio(p.rpm);
    if !free {
        p.pitch += (clearance * pitch - p.pitch) * 0.105 * authority;
        p.bank += (clearance * bank - p.bank) * 0.13 * authority;
    }

    // A freewheel clutch lets the disc overrun the turbine. Descending
    // airflow sustains RPM at low collective. A flare spends that energy.
    let engine_out = engine.cut || (!s.grounded() && engine.drive < 184);
    let descent_rate = (1.35 + height * 0.49).min(6.5);
    let climb = collective * if collective > 0. { 9.6 } else { descent_rate };
    let flow = (airspeed / 14.).min(1.);
    let cushion = (1. - height / 5.2).max(0.);
    let disk = (1. + 0.10 * cushion + 0.08 * flow) * direction(p.pitch).1 * direction(p.bank).1;
    let lift = 9.81 + (climb - s.vz) * 2.7;
    let requested = if engine_out {
        if s.grounded() {
            0.
        } else if collective > 0. {
            0.46 + 0.52 * collective
        } else {
            // Lowering the lever trades height for RPM. Retain enough
            // pitch at the low stop to arrest a runaway descent.
            let descent = -4.9 + collective * 1.6;
            ((9.81 + (descent - s.vz) * 2.) / (20. * disk.max(0.5))).clamp(0.16, 0.54)
        }
    } else {
        lift / (20. * disk.max(0.5))
    };
    // Unload the blades as the disc goes over. The normal governor
    // would otherwise demand maximum thrust toward the ground.
    let requested = if free {
        requested.min(1.) * (0.11 + 0.89 * ((disk + 0.64) * 1.4).clamp(0., 1.))
    } else {
        requested
    };
    let previous = p.power;
    p.power = spool(
        p.power,
        (requested.clamp(0., 1.) * f32::from(FULL)) as u8,
        13,
        15,
    );
    let blade = ratio(p.power);
    let stored = if s.grounded() {
        0
    } else {
        let feed = (wind.up - s.vz).max(0.) * (18. + 4. * flow);
        let drag = blade * 185. + 12.;
        (f32::from(p.rpm) + (feed - drag) * DT)
            .round()
            .clamp(0., f32::from(FULL)) as u8
    };
    let governor = engine
        .drive
        .saturating_sub(((blade - 0.6).max(0.) * 16.) as u8);
    let driven = spool(p.rpm, governor, 3, 4);
    p.rpm = stored.max(driven);
    let rpm = ratio(p.rpm);
    // Tail rotor compensation lags sudden collective changes.
    let torque = (ratio(previous) - blade) * ratio(engine.drive);
    if free {
        return aerobatics::rotor(s, p, stick, wind);
    }
    heading(
        p,
        if flying {
            (pedal * 1.32 - lateral * 0.58) * rpm + torque * 1.12
        } else {
            0.
        },
    );
    if !flying {
        s.vx = approach(s.vx, 0., 8.);
        s.vy = approach(s.vy, 0., 8.);
        s.vz = 0.;
        return;
    }
    s.vz += (20. * blade * disk * rpm * rpm - 9.81 + wind.up * flow) * DT;
    // Snap the last command step in the detent, once the governor catches.
    if !engine_out && collective == 0. && p.rpm == FULL && s.vz.abs() < 0.1 {
        s.vz = 0.;
    }
    let accel = -p.pitch * 20. * rpm;
    let slide = p.bank * 14. * rpm - side * 0.29;
    let drag = 0.11 + airspeed * 0.005;
    let drift = cyclic
        .abs()
        .max(lateral.abs())
        .max((speed(*s) * 0.05).min(1.));
    s.vx += (cos * accel + sin * slide - (s.vx - wind.east * drift) * drag) * DT;
    s.vy += (sin * accel - cos * slide - (s.vy - wind.north * drift) * drag) * DT;
    if cyclic == 0. && lateral == 0. && speed(*s) < 0.055 {
        s.vx = 0.;
        s.vy = 0.;
    }
}

fn wing(s: &mut PitState, p: &mut Pilot, stick: [f32; 4], brake: bool, height: f32, wind: Wind) {
    let [aileron, thrust, pedal, elevator] = stick;
    let taxi = s.grounded();
    let change = (thrust * 5.).round() as i16;
    p.power = (i16::from(p.power) + change).clamp(0, i16::from(FULL)) as u8;
    let throttle = ratio(p.power);
    let airspeed = wind.indicated(Kind::Plane, s.vx, s.vy, p.yaw);
    let target = if p.systems.cut {
        0
    } else {
        58 + (throttle * 182.) as u8
    };
    p.systems.drive = spool(p.systems.drive, target, 4, 5);
    let hard = brake || thrust < -0.4;
    let landing = hard || throttle < 0.45 || p.systems.cut;
    let free = aerobatics::flying(s, p, stick, landing, height, wind);
    let indicated = if free {
        wind.airspeed(*p, [s.vx, s.vy, s.vz])
    } else {
        airspeed
    };
    let windmill = ((indicated - 4.) * 1.8).min(108.) as u8;
    p.rpm = spool(p.rpm, p.systems.drive.max(windmill), 4, 4);
    // Use wheel speed on the ground. Once clear of the runway the
    // air mass carries the aircraft. Reproject before each course change.
    let mut v = if taxi { speed(*s) } else { airspeed };
    let rolling = if taxi {
        if hard {
            8.8
        } else if islands::paved(s.x, s.y) {
            0.65
        } else {
            2.3
        }
    } else {
        0.
    };
    let prop = ratio(p.systems.drive);
    // Induced drag rises with load in a turn. Climbing consumes kinetic
    // energy, and lowering the nose recovers airspeed even at idle.
    let thrust = if p.systems.cut {
        0.
    } else {
        // High-speed propeller pitch at the forward stop. Hold full
        // power for a fast pass, ease off for the governor's cruise
        // setting. No extra thrust during a takeoff or ground roll.
        let high = if taxi {
            0.
        } else {
            ((indicated - 38.) / 16.).clamp(0., 1.)
        };
        let held = (2. * thrust - 1.).clamp(0., 1.);
        (9.4 + 4.1 * held * high) * throttle * prop
    };
    if free {
        return aerobatics::fly(s, p, stick, thrust, wind);
    }
    let drag = 0.0027 * airspeed * airspeed
        + 1.6 * p.bank * p.bank
        + 0.44
        + 1.9 * ratio(p.systems.damage)
        + 0.016 * f32::from(p.systems.stall);
    let climb = if taxi { 0. } else { 9.81 * s.vz / v.max(12.) };
    v = (v + (thrust - drag - climb - rolling) * DT).clamp(0., 86.);
    let pressure = (airspeed * airspeed / (LIFTOFF * LIFTOFF)).min(1.);
    // In a steep turn the wing must carry more than one g. A rapid
    // pull can also separate the flow well above the level stall speed.
    // The flow takes longer to reattach than to break away.
    let path = ((s.vz - wind.up) / airspeed.max(11.)).clamp(-0.77, 0.77);
    let critical = STALL / direction(p.bank).1.max(0.35).sqrt();
    let slow = (critical + 1.5 - airspeed) / 5.;
    let stalled = ((p.pitch - path - 0.285) / 0.20).min(0.88);
    let separation = if taxi {
        0
    } else {
        (slow.max(stalled).clamp(0., 1.) * 127.) as u8
    };
    p.systems.stall = spool(p.systems.stall, separation, 17, 6);
    let stall = f32::from(p.systems.stall) / 127.;
    let bank = if taxi {
        0.
    } else {
        (aileron * 1.12 * (0.18 + 0.82 * pressure) * (1. - 0.68 * stall)
            + 0.17 * stall
            + 0.021 * wind.up)
            * (0.12 + height * 0.22).min(1.)
    };
    p.bank = approach(p.bank, bank, (bank - p.bank).abs() * 3.6 + 0.1);
    let pitch = if taxi {
        0.17 * elevator.max(0.) * pressure
    } else {
        // With power rolled off, trim the descent toward a shallow
        // approach and flare over the last few metres. Full deflection
        // on a key must still allow touchdown on the wheels. The pilot
        // can pull up early or dive at power, and a stall still sinks.
        // With the engine stopped, neutral seeks a glide rather than
        // holding the nose up until all kinetic energy is gone.
        let glide = if p.systems.cut {
            0.115 * (1. - elevator.abs())
        } else {
            0.
        };
        let mut angle = elevator * 0.47 - glide;
        if landing && elevator < 0. {
            let sink = (2.1 + 0.32 * height) / v.max(LIFTOFF);
            angle = angle.max(-sink);
        }
        angle * (1. - stall) - 0.36 * stall
    };
    let trim = if landing && (pitch > p.pitch || elevator < 0.) && height < 28. {
        0.19
    } else {
        0.10
    };
    p.pitch += (pitch - p.pitch) * trim;
    let (bank_sin, bank_cos) = direction(p.bank);
    let turn = if taxi {
        (pedal - aileron).clamp(-1., 1.) * (v / 4.).min(1.) / (1. + v * 0.055)
    } else {
        pedal * 0.40 - 13.5 * bank_sin / (bank_cos * v.max(16.))
    };
    heading(p, turn);
    if !taxi || (airspeed >= LIFTOFF && p.pitch > 0.045) {
        // Relative wind follows the flight path, so trimming the nose up
        // produces lift only while the wing has enough dynamic pressure.
        let alpha = p.pitch - path;
        let lift = (9.81 + alpha * 62.).clamp(-7., 32.) * pressure;
        let support = lift * bank_cos * (1. - 0.86 * stall);
        s.vz = (s.vz + (support - 9.81) * DT).clamp(-24., 22.);
        if elevator == 0.
            && pressure == 1.
            && p.bank.abs() < 0.017
            && p.pitch.abs() < 0.001
            && s.vz.abs() < 0.56
        {
            s.vz = 0.;
        }
    } else {
        s.vz = 0.;
    }
    let (sin, cos) = direction(p.yaw);
    // Wind across a runway loads the tyres until the wheels unload.
    // Blend only the lateral component, keeping forward energy continuous.
    let cross = if taxi {
        0.
    } else {
        (wind.east * sin - wind.north * cos) * (0.09 + height * 0.32).min(1.)
    };
    let along = if taxi {
        v
    } else {
        v + wind.east * cos + wind.north * sin
    };
    s.vx = cos * along + sin * cross;
    s.vy = sin * along - cos * cross;
}

/// Vector from the closest point on the centre line of the passage.
fn outward(x: f32) -> f32 {
    x - x.clamp(-PASSAGE, 0.)
}
pub fn returning(s: PitState, p: Pilot) -> bool {
    let dx = outward(s.x);
    if s.grounded() || dx * dx + s.y * s.y <= TURN_BACK * TURN_BACK {
        return false;
    }
    // A hovering helicopter can face seaward long after the brakes
    // have arrested its drift. Complete the turn before handing back.
    let (sin, cos) = direction(p.yaw);
    dx * s.vx + s.y * s.vy > 0. || dx * cos + s.y * sin > -0.16 * TURN_BACK
}

pub(super) fn fly(seed: u32, stands: &[Stand], s: &mut PitState, p: &mut Pilot, input: PitInput) {
    let previous = *s;
    let here = islands::terrain(seed, s.x, s.y).max(islands::SEA);
    let height = (s.z - here).max(0.);
    let rotorcraft = kind(p.slot) == Kind::Helicopter;
    // The aim channels are quantized on the wire. Decode to the same
    // steps before prediction and put neutral in an exact detent. In
    // particular, a zero trigger decodes to a very small negative float.
    let axis = |v: f32, span: f32| {
        if !v.is_finite() || v.abs() < 0.0001 {
            return 0.;
        }
        arena::snap(FieldType::quant_centered(span, 16), v).clamp(-1., 1.)
    };
    let mut stick = [
        f32::from(input.mx.max(-127)) / 127.,
        f32::from(input.my.max(-127)) / 127.,
        axis(input.yaw, 3.2),
        axis(input.pitch, 1.6),
    ];
    // The edge is open sea. Roll into a circuit before reaching the limit
    // of the sector rather than cutting or reflecting the velocity.
    if returning(*s, *p) {
        let (sin, cos) = direction(p.yaw);
        let dx = outward(s.x);
        let right = if dx * sin - s.y * cos > 0. { -1. } else { 1. };
        if rotorcraft {
            let pedal = if dx * cos + s.y * sin < -0.63 * TURN_BACK {
                0.
            } else {
                -right
            };
            stick = [0., 0.32, pedal, 0.];
        } else {
            stick = [right, 0., -right, 0.12];
        }
    }
    if s.z > CEILING - 32. && (rotorcraft || p.surfaces.is_none()) {
        stick[3] = stick[3].min(((CEILING - s.z) * 0.03).clamp(-1., 1.));
    }
    let wind = Wind::sample(*s);
    p.systems.impact = p.systems.impact.saturating_sub(5);
    if s.grounded() && speed(*s) < 0.42 && p.systems.impact == 0 {
        p.systems.damage = p.systems.damage.saturating_sub(2);
    }
    if rotorcraft {
        rotor(s, p, stick, height, wind);
    } else {
        wing(
            s,
            p,
            stick,
            input.buttons & PitInput::DASH != 0,
            height,
            wind,
        );
    }
    s.x += s.vx * DT;
    s.y += s.vy * DT;
    s.z += s.vz * DT;
    if s.z >= CEILING {
        s.z = CEILING;
        s.vz = s.vz.min(0.);
    }
    contact::contact(seed, stands, previous, s, p);
}
