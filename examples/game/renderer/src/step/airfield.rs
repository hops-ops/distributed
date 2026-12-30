//! Keep the canonical door radius, deck heights, input latches and flight
//! dynamics in game_sim. The network sends four extra words per pilot.
use super::*;
use game_sim::mobpit::airfield::{self, islands, Pilot, Stand, COUNT};

const LENGTH: usize = STEP_STATE_LEN + 4;
const REPORT: usize = 6;

struct Sample {
    state: PitState,
    pilot: Pilot,
    stands: Vec<Stand>,
}

fn sample(state: &[f64], reports: &[f64]) -> Result<Sample, &'static str> {
    if state.len() != LENGTH
        || !reports.len().is_multiple_of(REPORT)
        || reports.len() > COUNT * REPORT
    {
        return Err("invalid airfield sample");
    }
    let pilot = Pilot::read(std::array::from_fn(|i| state[STEP_STATE_LEN + i] as u32));
    let stands = reports
        .as_chunks::<REPORT>()
        .0
        .iter()
        .filter_map(|s| {
            let slot = u8_of(s[0]);
            (slot != pilot.slot && slot > 0 && usize::from(slot) <= COUNT).then(|| Stand {
                slot,
                x: finite(s[1]),
                y: finite(s[2]),
                z: finite(s[3]),
                heading: finite(s[4]),
                occupied: s[5] != 0.,
            })
        })
        .collect();
    Ok(Sample {
        state: unpack_state(state),
        pilot,
        stands,
    })
}

pub(crate) fn predict(
    state: &[f64],
    input: &[f64],
    reports: &[f64],
    seed: u32,
) -> Result<Vec<f64>, &'static str> {
    if input.len() != STEP_INPUT_LEN {
        return Err("invalid airfield input");
    }
    let Sample {
        mut state,
        mut pilot,
        stands,
    } = sample(state, reports)?;
    airfield::step(seed, &stands, &mut state, &mut pilot, unpack_input(input));
    let mut packed = pack_state(state).to_vec();
    packed.extend(pilot.words().map(f64::from));
    Ok(packed)
}

/// Return just the four flight axes. The caller sends them in place of
/// neutral stick samples and must disconnect on an empty response.
pub(crate) fn cruise(
    state: &[f64],
    seed: u32,
    destination: &[f64],
    engage: bool,
) -> Result<Vec<f64>, &'static str> {
    let Sample {
        state: s, pilot, ..
    } = sample(state, &[])?;
    let site: &[f64; 4] = destination.try_into().map_err(|_| "invalid waypoint")?;
    let site = site.map(finite);
    let plane = airfield::kind(pilot.slot) == airfield::Kind::Plane;
    let clearance = s.z - islands::terrain(seed, s.x, s.y).max(islands::SEA);
    let dx = site[0] - s.x;
    let leg = if plane {
        dx.abs()
    } else {
        dx.hypot(site[1] - s.y)
    };
    if engage && (leg < 2200. || clearance < 22. || plane && airfield::speed(s) < 18.) {
        return Ok(Vec::new());
    }
    Ok(
        airfield::cruise(seed, s, pilot, site).map_or_else(Vec::new, |input| {
            vec![
                f64::from(input.mx),
                f64::from(input.my),
                f64::from(input.yaw),
                f64::from(input.pitch),
            ]
        }),
    )
}

/// Signed door ID (negative if occupied or blocked), ground level, boundary assist,
/// nearest empty door, distance, bearing, horizontal wind and indicated
/// airspeed. Each remaining group of five values projects a door marker.
pub(crate) fn instruments(
    state: &[f64],
    reports: &[f64],
    seed: u32,
) -> Result<Vec<f64>, &'static str> {
    let Sample {
        state: s,
        stands,
        pilot,
    } = sample(state, reports)?;
    let at = if pilot.slot == 0 {
        airfield::nearby(s, &stands).map_or(0., |v| {
            f64::from(v.slot) * if v.occupied { -1. } else { 1. }
        })
    } else if pilot.exit_point(seed, s, &stands).is_none() {
        -f64::from(pilot.slot)
    } else {
        0.
    };
    let wind = airfield::Wind::sample(s);
    let mut info = vec![
        at,
        f64::from(islands::terrain(seed, s.x, s.y).max(islands::SEA)),
        f64::from(airfield::returning(s, pilot)),
        0.,
        0.,
        0.,
        f64::from(wind.east),
        f64::from(wind.north),
        f64::from(wind.indicated(airfield::kind(pilot.slot), s.vx, s.vy, pilot.yaw)),
    ];
    let mut nearest = f32::INFINITY;
    for stand in stands {
        let [x, y] = stand.step();
        let (dx, dy) = (x - s.x, y - s.y);
        let d = dx.hypot(dy);
        if d < nearest && !stand.occupied {
            nearest = d;
            info[3] = f64::from(stand.slot);
            info[4] = f64::from(d);
            info[5] = f64::from(dy.atan2(dx));
        }
        // The shell uses these world anchors for the aircraft labels.
        info.extend([
            f64::from(stand.slot),
            f64::from(x),
            f64::from(y),
            f64::from(stand.z),
            f64::from(stand.occupied),
        ]);
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cruise_suggests_stick_inputs_only_after_a_manual_takeoff() {
        let seed = game_sim::mobpit::DEFAULT_SEED;
        let dest = [-16326., 1620., 16., 360.];
        let mut state = pack_state(PitState::default()).to_vec();
        let mut pilot = Pilot {
            slot: 2,
            phase: airfield::Phase::Running,
            ..Pilot::default()
        };
        state.extend(pilot.words().map(f64::from));
        assert!(cruise(&state, seed, &dest, true).unwrap().is_empty());
        state[2] = 34.;
        state[8] = 1.;
        state[6] = 8.;
        assert!(cruise(&state, seed, &dest, true).unwrap().is_empty());
        state[6] = 30.;
        assert_eq!(cruise(&state, seed, &dest, true).unwrap().len(), 4);
        state[0] = -14000.;
        assert!(!cruise(&state, seed, &dest, false).unwrap().is_empty());
        state[0] = -8.;
        pilot.slot = 1;
        state[STEP_STATE_LEN..].copy_from_slice(&pilot.words().map(f64::from));
        let cape = [-2178., -1278., 63., 0.];
        assert_eq!(cruise(&state, seed, &cape, true).unwrap().len(), 4);
        pilot.systems.cut = true;
        state[STEP_STATE_LEN..].copy_from_slice(&pilot.words().map(f64::from));
        assert!(cruise(&state, seed, &dest, false).unwrap().is_empty());
    }
    #[test]
    fn wasm_layout_replays_door_and_motor_without_rounding_the_high_bits() {
        let seed = game_sim::mobpit::DEFAULT_SEED;
        let aircraft = airfield::HOME[0];
        let [x, y] = aircraft.step();
        let mut s = PitState {
            x,
            y,
            ..Default::default()
        };
        let mut p = Pilot::default();
        let mut state = pack_state(s).to_vec();
        state.extend([0.; 4]);
        let reports = [
            1.,
            f64::from(aircraft.x),
            f64::from(aircraft.y),
            0.,
            f64::from(aircraft.heading),
            0.,
        ];
        assert_eq!(instruments(&state, &reports, seed).unwrap()[0], 1.);
        for i in 0..215 {
            let buttons = if i < 13 {
                PitInput::INTERACT
            } else if i == 90 {
                PitInput::ATTACK
            } else {
                0
            };
            let input = [0., 0., f64::from(buttons), 0., 1., 0., 0.];
            let available = if p.slot == 0 { &[aircraft][..] } else { &[] };
            airfield::step(seed, available, &mut s, &mut p, unpack_input(&input));
            state = predict(&state, &input, &reports, seed).unwrap();
            assert_eq!(&state[..STEP_STATE_LEN], &pack_state(s));
            assert_eq!(&state[STEP_STATE_LEN..], &p.words().map(f64::from));
        }
        assert!(s.z > 5.);
    }
}
