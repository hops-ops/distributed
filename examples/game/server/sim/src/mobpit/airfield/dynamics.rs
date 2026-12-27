//! Assisted flight at the command clock (30 Hz). Controls request attitude,
//! never position. Airspeed, rotor authority, drag and weight decide whether
//! the vehicle will actually leave the surface.
use super::*;

fn approach(a: f32, b: f32, rate: f32) -> f32 {
    a + (b - a).clamp(-rate * DT, rate * DT)
}

fn heading(p: &mut Pilot, rate: f32) {
    p.turn += (rate - p.turn) * 0.16;
    p.yaw = wrap(p.yaw + p.turn * DT);
}

fn rotor(s: &mut PitState, p: &mut Pilot, stick: [f32; 4], height: f32) {
    let [lateral, cyclic, pedal, collective] = stick;
    p.rpm = p.rpm.saturating_add(3).min(FULL);
    let drive = f32::from(p.rpm) / f32::from(FULL);
    let (sin, cos) = direction(p.yaw);
    let forward = s.vx * cos + s.vy * sin;
    let side = s.vx * sin - s.vy * cos;
    let flying = !s.grounded() || (collective > 0.05 && drive > 0.88);
    let cyclic = if flying { cyclic } else { 0. };
    let lateral = if flying { lateral } else { 0. };
    // Opposite cyclic on release arrests a drift. Keep the rotor disc
    // clear of the ground when flaring onto the skids.
    let clearance = (0.28 + height * 0.6).min(1.);
    let pitch = -cyclic * 0.39 + (1. - cyclic.abs()) * (forward * 0.12).clamp(-0.33, 0.33);
    let bank = lateral * 0.42 - (1. - lateral.abs()) * (side * 0.14).clamp(-0.35, 0.35);
    p.pitch += (clearance * pitch - p.pitch) * 0.105;
    p.bank += (clearance * bank - p.bank) * 0.13;
    heading(
        p,
        if flying {
            pedal * 1.32 - lateral * 0.58
        } else {
            0.
        },
    );
    let descent_rate = (1.35 + height * 0.49).min(6.5);
    let climb = collective * if collective > 0. { 9.6 } else { descent_rate };
    let power = (0.56 + collective * 0.30 + 0.15 * (p.pitch.abs() + p.bank.abs())).clamp(0., 1.);
    p.power = (power * f32::from(FULL) * drive).round() as u8;
    if !flying {
        s.vx = approach(s.vx, 0., 8.);
        s.vy = approach(s.vy, 0., 8.);
        s.vz = 0.;
        return;
    }
    // A collective governor holds climb rate with neutral input. The
    // small extra efficiency close to the ground simulates ground effect.
    let lift = (9.81 + (climb - s.vz) * 2.7).clamp(1., 20. + 2. * (1. - clearance)) * drive * drive;
    s.vz += (lift - 9.81) * DT;
    // Brake the last fraction of a metre per second. Without this the
    // nearest representable acceleration is zero before the hover settles.
    if collective == 0. && drive == 1. && s.vz.abs() < 0.05 {
        s.vz = 0.;
    }
    let accel = -p.pitch * 20. * drive;
    let slide = p.bank * 14. * drive - side * 0.29;
    let drag = 0.11 + speed(*s) * 0.005;
    s.vx += (cos * accel + sin * slide - s.vx * drag) * DT;
    s.vy += (sin * accel - cos * slide - s.vy * drag) * DT;
    if cyclic == 0. && lateral == 0. && speed(*s) < 0.055 {
        s.vx = 0.;
        s.vy = 0.;
    }
}

fn wing(s: &mut PitState, p: &mut Pilot, stick: [f32; 4], brake: bool, height: f32) {
    let [aileron, thrust, pedal, elevator] = stick;
    let taxi = s.grounded();
    let change = (thrust * 5.).round() as i16;
    p.power = (i16::from(p.power) + change).clamp(0, i16::from(FULL)) as u8;
    let throttle = f32::from(p.power) / f32::from(FULL);
    let target = 58 + (throttle * 182.) as u8;
    p.rpm = p
        .rpm
        .saturating_add(4)
        .min(target.max(p.rpm.saturating_sub(4)));
    let mut v = speed(*s);
    let hard = brake || thrust < -0.4;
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
    let prop = (f32::from(p.rpm) / f32::from(FULL)).max(0.);
    // Induced drag rises with load in a turn. Climbing consumes kinetic
    // energy, and lowering the nose recovers airspeed even at idle.
    let landing = hard || throttle < 0.45;
    let thrust = 9.4 * throttle * prop;
    let drag = 0.0027 * v * v + 1.6 * p.bank * p.bank + 0.44;
    let climb = if taxi { 0. } else { 9.81 * s.vz / v.max(12.) };
    v = (v + (thrust - drag - climb - rolling) * DT).clamp(0., 74.);
    let pressure = (v * v / (LIFTOFF * LIFTOFF)).min(1.);
    let stall = ((STALL + 1.5 - v) / 5.0).clamp(0., 1.);
    let bank = if taxi {
        0.
    } else {
        aileron * 1.12 * (0.18 + 0.82 * pressure) * (0.12 + height * 0.22).min(1.)
    };
    p.bank = approach(p.bank, bank, (bank - p.bank).abs() * 3.6 + 0.1);
    let pitch = if taxi {
        0.17 * elevator.max(0.) * pressure
    } else {
        // With power rolled off, trim the descent toward a shallow
        // approach and flare over the last few metres. Full deflection
        // on a key must still allow touchdown on the wheels. The pilot
        // can pull up early or dive at power, and a stall still sinks.
        let mut angle = elevator * 0.47;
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
        pedal * 0.20 - 13.5 * bank_sin / (bank_cos * v.max(16.))
    };
    heading(p, turn);
    if !taxi || (v >= LIFTOFF && p.pitch > 0.045) {
        // Relative wind follows the flight path, so trimming the nose up
        // produces lift only while the wing has enough dynamic pressure.
        let path = (s.vz / v.max(11.)).clamp(-0.77, 0.77);
        let alpha = p.pitch - path;
        let lift = (9.81 + alpha * 62.).clamp(-7., 32.) * pressure;
        let support = lift * bank_cos * (1. - 0.86 * stall);
        s.vz = (s.vz + (support - 9.81) * DT).clamp(-24., 22.);
        if elevator == 0.
            && pressure == 1.
            && p.bank.abs() < 0.005
            && p.pitch.abs() < 0.001
            && s.vz.abs() < 0.18
        {
            s.vz = 0.;
        }
    } else {
        s.vz = 0.;
    }
    let (sin, cos) = direction(p.yaw);
    s.vx = cos * v;
    s.vy = sin * v;
}

fn wreck(s: &mut PitState, p: &mut Pilot) {
    p.phase = Phase::Wreck;
    p.ticks = 0;
    p.power = 0;
    *s = still(*s);
}

pub fn returning(s: PitState, p: Pilot) -> bool {
    if s.grounded() || s.x * s.x + s.y * s.y <= TURN_BACK * TURN_BACK {
        return false;
    }
    // A hovering helicopter can face seaward long after the brakes
    // have arrested its drift. Complete the turn before handing back.
    let (sin, cos) = direction(p.yaw);
    s.x * s.vx + s.y * s.vy > 0. || s.x * cos + s.y * sin > -0.16 * TURN_BACK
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
        let right = if s.x * sin - s.y * cos > 0. { -1. } else { 1. };
        if rotorcraft {
            let pedal = if s.x * cos + s.y * sin < -0.63 * TURN_BACK {
                0.
            } else {
                -right
            };
            stick = [0., 0.32, pedal, 0.];
        } else {
            stick = [right, 0., -right, 0.12];
        }
    }
    if s.z > CEILING - 32. {
        stick[3] = stick[3].min(((CEILING - s.z) * 0.03).clamp(-1., 1.));
    }
    if rotorcraft {
        rotor(s, p, stick, height);
    } else {
        wing(s, p, stick, input.buttons & PitInput::DASH != 0, height);
    }
    s.x += s.vx * DT;
    s.y += s.vy * DT;
    s.z += s.vz * DT;
    if s.z >= CEILING {
        s.z = CEILING;
        s.vz = s.vz.min(0.);
    }
    // Contact at the tips as well as at the fuselage prevents flying
    // through a hangar with a wing, or taxiing through another tail.
    let (sin, cos) = direction(p.yaw);
    for [f, r, h] in if rotorcraft {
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
    } {
        let x = s.x + f * cos + r * sin;
        let y = s.y + f * sin - r * cos;
        let z = s.z + h + f * p.pitch - r * p.bank;
        let terrain = islands::terrain(seed, x, y);
        let collision = islands::solid(seed, x, y, z, 0.8)
            || stands.iter().any(|v| v.slot != p.slot && v.blocks(x, y, z))
            || terrain > z + 0.28;
        if collision || x.abs() > LIMIT || y.abs() > LIMIT {
            let impact = speed(*s) > 7. || s.vz < -4.;
            *s = previous;
            s.vx = 0.;
            s.vy = 0.;
            s.vz = 0.;
            if impact {
                wreck(s, p);
            } else {
                p.power = 0;
            }
            return;
        }
    }
    let ground = islands::terrain(seed, s.x, s.y);
    if s.z <= ground.max(islands::SEA) + 0.001 && s.vz <= 0.01 {
        s.z = ground.max(islands::SEA);
        if ground <= islands::SEA + 0.08
            || s.vz < -6.
            || p.bank.abs() > 0.46
            || (rotorcraft && speed(*s) > 9.)
            || (!rotorcraft && p.pitch < -0.30)
        {
            wreck(s, p);
            return;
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
