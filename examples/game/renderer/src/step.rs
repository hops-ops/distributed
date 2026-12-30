//! [`game_sim::mobpit::pit_step`] as a flat numeric call the browser can make
//! without the `dg_predict_*` scratch buffer.

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod airfield;

#[cfg(any(target_arch = "wasm32", test))]
use game_sim::mobpit::{crossing, into_neighbour, RoomMovement, ROOM_SIZE};
use game_sim::mobpit::{pit_step, PitInput, PitRoomContext, PitState};

/// Numbers in a predicted state: `x y vx vy dash cd z vz air buf held ambient travel drive dents`.
pub const STEP_STATE_LEN: usize = 15;
/// Numbers in one input: `mx my buttons yaw pitch shot delayMs`.
pub const STEP_INPUT_LEN: usize = 7;

/// A packed step was the wrong length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepError {
    /// `state` was not [`STEP_STATE_LEN`] numbers.
    StateLength(usize),
    /// `input` was not [`STEP_INPUT_LEN`] numbers.
    InputLength(usize),
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StateLength(n) => {
                write!(f, "predicted state needs {STEP_STATE_LEN} numbers, got {n}")
            }
            Self::InputLength(n) => {
                write!(f, "input needs {STEP_INPUT_LEN} numbers, got {n}")
            }
        }
    }
}

impl std::error::Error for StepError {}

/// Run one predicted tick. `dt` is ignored by `pit_step` (the server tick is
/// fixed); the shell still passes the command-frame length.
///
/// # Errors
///
/// [`StepError`] when `state` or `input` is the wrong length.
pub fn step_components(
    state: &[f64],
    input: &[f64],
    seed: u32,
    room_x: i32,
    room_y: i32,
) -> Result<[f64; STEP_STATE_LEN], StepError> {
    step_and_input(state, input, seed, room_x, room_y).map(|(next, _)| next)
}

fn step_and_input(
    state: &[f64],
    input: &[f64],
    seed: u32,
    room_x: i32,
    room_y: i32,
) -> Result<([f64; STEP_STATE_LEN], PitInput), StepError> {
    let (player, command) = unpack_step(state, input)?;
    let context = PitRoomContext {
        seed,
        x: room_x,
        y: room_y,
    };
    Ok((
        pack_state(pit_step(&player, &command, &context, 0.)),
        command,
    ))
}

fn unpack_step(state: &[f64], input: &[f64]) -> Result<(PitState, PitInput), StepError> {
    if state.len() != STEP_STATE_LEN {
        return Err(StepError::StateLength(state.len()));
    }
    if input.len() != STEP_INPUT_LEN {
        return Err(StepError::InputLength(input.len()));
    }
    Ok((unpack_state(state), unpack_input(input)))
}

/// At 15 m/s a 100 ms reply can arrive after the source passage ends.
/// Simulate against the watched block, still relative to the camera's
/// old origin. Only commands go over the wire. The signed axis (1 for x,
/// 2 for y) lives on each predicted pose, so replays and the hysteresis
/// band at a crossing agree even if a collision pushes the car back.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn step_with_neighbour<'a>(
    state: &[f64],
    input: &[f64],
    context: PitRoomContext,
    previous: i8,
    neighbour: impl FnOnce(PitRoomContext) -> Option<&'a RoomMovement>,
) -> Result<([f64; STEP_STATE_LEN], i8), StepError> {
    let (player, command) = unpack_step(state, input)?;
    let active = match previous {
        1 | -1 => Some((i32::from(previous), 0)),
        2 | -2 => Some((0, i32::from(previous.signum()))),
        _ => None,
    };
    let edge = active.or_else(|| {
        if player.drive == 0 {
            None
        } else {
            crossing(player.x, player.y)
        }
    });
    let destination = edge.and_then(|(dx, dy)| {
        let target = PitRoomContext {
            x: context.x + dx,
            y: context.y + dy,
            ..context
        };
        neighbour(target).map(|room| (dx, dy, room))
    });
    let Some((dx, dy, room)) = destination else {
        return Ok((pack_state(pit_step(&player, &command, &context, 0.)), 0));
    };
    let x = f64::from(dx) * f64::from(ROOM_SIZE);
    let y = f64::from(dy) * f64::from(ROOM_SIZE);
    let local = if active.is_some() {
        // Undo the translation before narrowing back to simulation precision.
        PitState {
            x: (state[0] - x) as f32,
            y: (state[1] - y) as f32,
            ..player
        }
    } else {
        into_neighbour((dx, dy), player)
    };
    let next = room.step(local, command);
    if crossing(next.x, next.y) == Some((-dx, -dy)) {
        return Ok((pack_state(into_neighbour((-dx, -dy), next)), 0));
    }
    // The local simulation has already applied wire precision.
    // Quantizing again here would pin the wheels to ±22 m.
    let mut pose = pack_state(next);
    pose[0] += x;
    pose[1] += y;
    Ok((pose, (dx + 2 * dy) as i8))
}

/// The WebGPU shell reuses one state + command buffer through a replay.
/// The first command slot is free after the step. Return the new direction
/// there, or NaN to keep the previous (possibly server-corrected) facing.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn step_frame(
    frame: &mut [f64],
    seed: u32,
    room_x: i32,
    room_y: i32,
) -> Result<(), StepError> {
    let len = frame.len();
    let (state, command) = frame
        .split_at_mut_checked(STEP_STATE_LEN)
        .ok_or(StepError::StateLength(len))?;
    let (next, input) = step_and_input(state, command, seed, room_x, room_y)?;
    // In a vehicle the axes are pedals and steering, not a world heading.
    // The room keeps the last chassis heading on the dismount tick.
    let drive = if next[13] != 0. { next[13] } else { state[13] };
    command[0] = if drive != 0. {
        f64::from(game_sim::mobpit::street::Drive(drive as u32).yaw())
    } else {
        input.controls().facing().map_or(f64::NAN, f64::from)
    };
    state.copy_from_slice(&next);
    Ok(())
}

fn unpack_state(state: &[f64]) -> PitState {
    PitState {
        x: finite(state[0]),
        y: finite(state[1]),
        vx: finite(state[2]),
        vy: finite(state[3]),
        dash: u8_of(state[4]),
        cd: u8_of(state[5]),
        z: finite(state[6]),
        vz: finite(state[7]),
        air: u8_of(state[8]),
        buf: u8_of(state[9]),
        held: state[10] != 0.0,
        ambient: state[11] as u32,
        travel: u8_of(state[12]),
        drive: state[13] as u32,
        dents: state[14] as u32,
    }
}

fn unpack_input(input: &[f64]) -> PitInput {
    PitInput {
        mx: i8_of(input[0]),
        my: i8_of(input[1]),
        buttons: u16_of(input[2]),
        yaw: finite(input[3]),
        pitch: finite(input[4]),
        shot: u16_of(input[5]),
        delay_ms: u16_of(input[6]),
    }
}

fn pack_state(state: PitState) -> [f64; STEP_STATE_LEN] {
    [
        f64::from(state.x),
        f64::from(state.y),
        f64::from(state.vx),
        f64::from(state.vy),
        f64::from(state.dash),
        f64::from(state.cd),
        f64::from(state.z),
        f64::from(state.vz),
        f64::from(state.air),
        f64::from(state.buf),
        if state.held { 1.0 } else { 0.0 },
        f64::from(state.ambient),
        f64::from(state.travel),
        f64::from(state.drive),
        f64::from(state.dents),
    ]
}

fn finite(value: f64) -> f32 {
    if value.is_finite() {
        value as f32
    } else {
        0.0
    }
}

fn u8_of(value: f64) -> u8 {
    if value.is_finite() {
        value.round().clamp(0.0, 255.0) as u8
    } else {
        0
    }
}

fn i8_of(value: f64) -> i8 {
    if value.is_finite() {
        value.round().clamp(-128.0, 127.0) as i8
    } else {
        0
    }
}

fn u16_of(value: f64) -> u16 {
    if value.is_finite() {
        value.round().clamp(0.0, 65535.0) as u16
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, PitRoomContext};

    fn pack_input(input: PitInput) -> [f64; STEP_INPUT_LEN] {
        [
            f64::from(input.mx),
            f64::from(input.my),
            f64::from(input.buttons),
            f64::from(input.yaw),
            f64::from(input.pitch),
            f64::from(input.shot),
            f64::from(input.delay_ms),
        ]
    }

    fn matches(packed: [f64; STEP_STATE_LEN], state: PitState) -> bool {
        let again = pack_state(state);
        packed
            .iter()
            .zip(again)
            .all(|(got, expect)| (got - expect).abs() < 1e-5)
    }

    #[test]
    fn step_components_matches_pit_step_for_move_and_jump() {
        let cases = [
            PitInput {
                mx: 127,
                my: 0,
                ..PitInput::default()
            },
            PitInput {
                mx: 0,
                my: -90,
                buttons: PitInput::JUMP,
                ..PitInput::default()
            },
            PitInput {
                mx: -40,
                my: 40,
                buttons: PitInput::DASH,
                yaw: 1.2,
                pitch: -0.4,
                shot: 9,
                delay_ms: 40,
            },
        ];
        let mut state = PitState {
            x: 1.5,
            y: -2.0,
            z: 0.25,
            ..PitState::default()
        };
        let room = PitRoomContext {
            seed: 3,
            x: -1,
            y: 4,
        };
        for input in cases {
            let direct = pit_step(&state, &input, &room, 1.0 / 30.0);
            let packed = step_components(&pack_state(state), &pack_input(input), 3, -1, 4)
                .expect("packed lengths match the step");
            assert!(
                matches(packed, direct),
                "packed {packed:?} diverged from {direct:?}"
            );
            state = direct;
        }
    }

    #[test]
    fn a_late_ticket_keeps_the_exact_driving_path_and_hits_the_next_blocks_parked_car() {
        use game_sim::mobpit::street::{Drive, Parking, Vehicle, WHEELS};
        use std::f32::consts::FRAC_PI_2;

        let market = PitRoomContext {
            seed: game_sim::mobpit::DEFAULT_SEED,
            x: 20,
            y: -60,
        };
        let source = RoomMovement::new(market);
        let target = PitRoomContext { y: -59, ..market };
        let mut north = RoomMovement::new(target);
        let car = PitState {
            x: 2.06,
            y: 20.58,
            vy: 10.,
            drive: Drive::new(121, FRAC_PI_2, 0.).0,
            travel: WHEELS,
            ..PitState::default()
        };
        let gas = PitInput {
            my: 127,
            ..PitInput::default()
        };
        let (_, arrival) = source.onward(car).unwrap();
        for blocked in [false, true] {
            if blocked {
                north.restore_parking(
                    &Parking(vec![Vehicle {
                        taxi: None,
                        drive: Drive::new(171, FRAC_PI_2, 0.),
                        locals: 0,
                        dents: 0,
                        x: car.x,
                        y: -17.4,
                        z: 0.,
                    }])
                    .pack(),
                );
            }
            let mut predicted = pack_state(car);
            let mut preview = 0;
            let mut actual = arrival;
            for _ in 0..18 {
                (predicted, preview) =
                    step_with_neighbour(&predicted, &pack_input(gas), market, preview, |to| {
                        assert_eq!(to, target);
                        Some(&north)
                    })
                    .unwrap();
                assert_eq!(preview, 2);
                actual = north.step(actual, gas);
                let mut transferred = predicted;
                transferred[1] -= f64::from(ROOM_SIZE);
                assert!(
                    matches(transferred, actual),
                    "{transferred:?} vs {actual:?}"
                );
            }
            if blocked {
                assert!(predicted[1] <= f64::from(car.y));
            } else {
                assert!(predicted[1] > 26., "stopped at the source passage");
            }
            // Back out through the same door before the ticket arrives.
            let reverse = PitInput { my: -127, ..gas };
            for _ in 0..180 {
                (predicted, preview) =
                    step_with_neighbour(&predicted, &pack_input(reverse), market, preview, |_| {
                        Some(&north)
                    })
                    .unwrap();
                actual = north.step(actual, reverse);
                if let Some((to, back)) = north.onward(actual) {
                    assert_eq!(to, (market.x, market.y));
                    assert_eq!(preview, 0);
                    assert!(matches(predicted, back));
                    break;
                }
                assert_eq!(preview, 2);
            }
            assert_eq!(preview, 0, "never backed out");
        }
        let state = pack_state(car);
        let (unknown, preview) =
            step_with_neighbour(&state, &pack_input(gas), market, 0, |_| None).unwrap();
        assert_eq!(preview, 0);
        assert!(matches(unknown, source.step(car, gas)));
    }

    #[test]
    fn reversing_keeps_the_chassis_heading_in_the_shared_input_frame() {
        use game_sim::mobpit::street::{Drive, WHEELS};
        let state = PitState {
            x: 2.06,
            y: 7.,
            drive: Drive::new(121, std::f32::consts::FRAC_PI_2, 0.).0,
            travel: WHEELS,
            ..PitState::default()
        };
        let reverse = PitInput {
            my: -127,
            ..PitInput::default()
        };
        let mut frame = [0.; STEP_STATE_LEN + STEP_INPUT_LEN];
        frame[..STEP_STATE_LEN].copy_from_slice(&pack_state(state));
        frame[STEP_STATE_LEN..].copy_from_slice(&pack_input(reverse));
        step_frame(&mut frame, game_sim::mobpit::DEFAULT_SEED, 20, -60).unwrap();
        let next = unpack_state(&frame);
        assert_ne!(next.drive, 0);
        assert_eq!(frame[STEP_STATE_LEN], f64::from(Drive(next.drive).yaw()));
        assert!(frame[STEP_STATE_LEN] > 0.);
    }

    #[test]
    fn replay_turns_only_for_movement_or_aim_and_preserves_the_step() {
        let mut frame = [0.; STEP_STATE_LEN + STEP_INPUT_LEN];
        let cases = [
            (
                PitInput {
                    mx: 20,
                    ..Default::default()
                },
                None,
            ),
            (
                PitInput {
                    my: -127,
                    ..Default::default()
                },
                Some(-std::f32::consts::FRAC_PI_2),
            ),
            (
                PitInput {
                    buttons: PitInput::AIM,
                    mx: 100,
                    yaw: 0.7,
                    ..Default::default()
                },
                Some(0.7),
            ),
            (
                PitInput {
                    buttons: PitInput::BED_TWO | PitInput::NO_COMP,
                    mx: 113,
                    my: 62,
                    ..Default::default()
                },
                None,
            ),
        ];
        for (input, expected) in cases {
            let command = pack_input(input);
            let next = step_components(&frame[..STEP_STATE_LEN], &command, 3, -1, 4).unwrap();
            frame[STEP_STATE_LEN..].copy_from_slice(&command);
            step_frame(&mut frame, 3, -1, 4).unwrap();
            assert_eq!(frame[..STEP_STATE_LEN], next);
            let facing = frame[STEP_STATE_LEN];
            assert_eq!(facing.is_finite().then_some(facing as f32), expected);
        }
    }

    #[test]
    fn step_components_rejects_a_short_buffer() {
        assert_eq!(step_frame(&mut [], 0, 0, 0), Err(StepError::StateLength(0)));
        assert_eq!(
            step_frame(&mut [0.; STEP_STATE_LEN], 0, 0, 0),
            Err(StepError::InputLength(0))
        );
        assert_eq!(
            step_components(&[], &[0.0; STEP_INPUT_LEN], 0, 0, 0),
            Err(StepError::StateLength(0))
        );
        assert_eq!(
            step_components(&[0.0; STEP_STATE_LEN], &[], 0, 0, 0),
            Err(StepError::InputLength(0))
        );
    }

    #[test]
    fn room_layout_and_terrain_are_pure() {
        let room = PitRoomContext {
            seed: 7,
            x: 2,
            y: -1,
        };
        assert_eq!(pit_room(&room), pit_room(&room));
        let ground = terrain(&room);
        assert_eq!(
            ground.heights.len(),
            usize::from(ground.nx) * usize::from(ground.ny)
        );
        assert!(ground.nx > 1 && ground.ny > 1);
    }
}
