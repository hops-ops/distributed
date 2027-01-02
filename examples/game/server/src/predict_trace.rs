//! Native traces of every demo's client-predicted step over recorded input
//! streams, and of every `#[game_pure]` function over recorded arguments:
//! the reference side of the native ↔ WebAssembly exact-match proof.
//! `game-demos predict-trace` prints them as JSON; the client's
//! `tests/prediction-wasm.test.mjs` replays the same streams and arguments
//! through each surface's compiled module and requires every state and
//! result to be byte-identical.
//!
//! Every step runs through [`step_bytes`] and every function through
//! [`call_bytes`], the same decode → run → encode paths the WASM exports
//! take, so the comparison covers the ABI as well as the arithmetic. Inputs
//! are raw payload bytes, deliberately including values the decoder
//! sanitizes (`-128` sticks, unknown button bits).

use distributed_game::prediction::{step_bytes, PredictContext, PredictStep};
use distributed_game::pure::{call_bytes, GamePure};
use distributed_game::Wire;
use distributed_game_world::masonry::{wire, Loose, Piece};
use game_sim::arena;
use game_sim::mobpit::earth::camera::{TunnelOrbit, TunnelViewFn};
use game_sim::mobpit::earth::{
    EarthReport, PoolReport, SurveyEarthFn, SurveyRequest, TellEarthFn, TellPoolsFn,
};
use game_sim::mobpit::{ruin::PiecesReport, PitStep, TellPiecesFn};
use serde_json::{json, Value};

/// Deterministic xorshift32 (streams must be identical on every run).
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    fn stick(&mut self) -> u8 {
        match self.next() % 8 {
            0 => 0,
            1 => 0x80, // -128: sanitized to -127
            2 => 127,
            3 => 0x81, // -127
            _ => self.next() as u8,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A recorded stream: the start state, the context and one payload per frame.
struct Stream {
    name: String,
    /// Starting building damage and parked vehicles reported by the room.
    told: Option<Vec<u8>>,
    earth: Option<Vec<u8>>,
    start: Vec<u8>,
    context: Vec<u8>,
    inputs: Vec<Vec<u8>>,
}

fn trace<P: PredictStep>(streams: Vec<Stream>) -> Value {
    let streams: Vec<Value> = streams
        .into_iter()
        .map(|stream| {
            if let Some(told) = &stream.told {
                call_bytes::<TellPiecesFn>(told).expect("a report");
            }
            if let Some(earth) = &stream.earth {
                call_bytes::<TellEarthFn>(earth).expect("an excavation");
            }
            let mut state = stream.start.clone();
            let mut states = Vec::with_capacity(stream.inputs.len());
            for input in &stream.inputs {
                state = step_bytes::<P>(&state, input, &stream.context, arena::DT)
                    .unwrap_or_else(|e| panic!("{} {}: {e:?}", P::EXPORT, stream.name));
                states.push(hex(&state));
            }
            json!({
                "name": stream.name,
                "told": stream.told.as_deref().map(hex),
                "earth": stream.earth.as_deref().map(hex),
                "start": hex(&stream.start),
                "context": hex(&stream.context),
                "inputs": stream.inputs.iter().map(|i| hex(i)).collect::<Vec<_>>(),
                "states": states,
            })
        })
        .collect();
    json!({ "export": P::EXPORT, "kind": P::KIND, "streams": streams })
}

fn state_bytes<T: Wire>(state: &T) -> Vec<u8> {
    distributed_game::codec::to_bytes(state)
}

/// The Arena movement script (acceleration, diagonals, partial stick,
/// dashes along stick and velocity, held dash, pillar and wall contact),
/// as `[mx, my, buttons]`; `extra` appends bytes (Mob Pit / Ripple bits).
fn scripted(extra: &dyn Fn(usize) -> Vec<u8>) -> Vec<Vec<u8>> {
    let dash = arena::BUTTON_DASH;
    let script: [([i8; 2], u8, usize); 10] = [
        ([127, 0], 0, 20),
        ([90, 90], 0, 15),
        ([30, -64], 0, 10),
        ([0, 0], dash, 1),
        ([0, 0], 0, 12),
        ([-127, 0], dash, 8),
        ([-128, 5], 0, 40),
        ([127, 127], 0, 60),
        ([0, 127], dash, 70),
        ([0, -127], 0, 120),
    ];
    let mut out = Vec::new();
    for ([mx, my], buttons, n) in script {
        for _ in 0..n {
            let mut frame = vec![mx as u8, my as u8, buttons];
            frame.extend(extra(out.len()));
            out.push(frame);
        }
    }
    out
}

/// Random held inputs (1–20 frames each) over the whole byte range.
fn random(seed: u32, frames: usize, extra_bytes: usize) -> Vec<Vec<u8>> {
    let mut rng = Rng(seed);
    let mut out = Vec::with_capacity(frames);
    while out.len() < frames {
        let mut frame = vec![rng.stick(), rng.stick(), rng.next() as u8];
        for _ in 0..extra_bytes {
            frame.push(rng.next() as u8);
        }
        let hold = 1 + rng.next() as usize % 20;
        for _ in 0..hold.min(frames - out.len()) {
            out.push(frame.clone());
        }
    }
    out
}

/// Mob Pit's step in the entrance (the classic pillars) and in rooms of
/// other seeded patterns (the context names the room; its obstacles are
/// generated inside the step).
/// Mob Pit frames from `[mx, my, buttons]` frames: the aim and shot
/// fields (varint-encoded) filled from a seeded generator, every button bit
/// kept (unknown ones are cleared by the decoder).
fn pit_frames(frames: Vec<Vec<u8>>, seed: u32) -> Vec<Vec<u8>> {
    use distributed_game::GameInput;
    use game_sim::mobpit::PitInput;
    let mut rng = Rng(0x7a11_0000 ^ seed.max(1));
    frames
        .into_iter()
        .map(|f| {
            let unit = |r: &mut Rng| (r.next() >> 8) as f32 / 16_777_216.0;
            PitInput {
                mx: f[0] as i8,
                my: f[1] as i8,
                buttons: f[2].into(),
                yaw: (unit(&mut rng) - 0.5) * 6.2,
                pitch: unit(&mut rng) * 3.0 - 1.5,
                shot: rng.next() as u16,
                delay_ms: (rng.next() % 900) as u16,
            }
            .to_payload()
        })
        .collect()
}

fn pit_streams() -> Vec<Stream> {
    use game_sim::mobpit::{canonicalize, room_obstacles, PitRoomContext, PitState, DEFAULT_SEED};
    let context = |x: i32, y: i32| {
        PitRoomContext {
            seed: DEFAULT_SEED,
            x,
            y,
        }
        .encode_context()
    };
    let start = |x: f32, y: f32| {
        state_bytes(&canonicalize(PitState {
            x,
            y,
            ..PitState::default()
        }))
    };
    // The capsule script with a jump every 37 frames (the jump bit is 0x04).
    let scripted_jumps: Vec<Vec<u8>> = scripted(&|_| Vec::new())
        .into_iter()
        .enumerate()
        .map(|(i, mut f)| {
            if i % 37 < 3 {
                f[2] |= 0x04;
            }
            f
        })
        .collect();
    let scripted_jumps = pit_frames(scripted_jumps, 7);
    let mut streams = vec![
        Stream {
            name: "scripted + jumps".into(),
            told: None,
            earth: None,
            start: start(-5.0, -5.0),
            context: context(0, 0),
            inputs: scripted_jumps,
        },
        Stream {
            name: "random".into(),
            told: None,
            earth: None,
            start: start(8.0, 3.0),
            context: context(0, 0),
            inputs: pit_frames(random(0x1234_5678, 3000, 0), 1),
        },
        Stream {
            name: "corner".into(),
            told: None,
            earth: None,
            start: start(18.5, -18.5),
            context: context(0, 0),
            inputs: pit_frames(random(0x0bad_cafe, 600, 0), 2),
        },
    ];
    // Replay the same hall at both elevations. The first walker passes
    // under the gallery, the second takes the steps and hits the back wall.
    for (route, x, y) in [
        ("through the guild hall", 11., 3.),
        ("up the gallery", 6.4, 9.),
    ] {
        streams.push(Stream {
            name: format!("Coppercross {route}"),
            earth: None,
            told: None,
            start: start(x, y),
            context: context(20, -60),
            inputs: pit_frames(vec![vec![0, 127, 0]; 96], 20),
        });
    }
    // The driver looks around independently, accelerates, steers, brakes,
    // reverses and gets off. Exercise every chassis and the parking codec.
    use game_sim::mobpit::{street, PitInput};
    let market = PitRoomContext {
        seed: DEFAULT_SEED,
        x: 20,
        y: -60,
    };
    let inventory = street::Parking(street::bays(&market));
    for v in &inventory.0 {
        let [x, y] = v.point(0., v.drive.kind().unwrap().chassis().width + 0.58);
        let mut frames = vec![vec![0, 0, PitInput::INTERACT as u8]];
        for (steps, steer, gas, flags) in [
            (29, 0i8, 127i8, 0),
            (9, 71, 127, 0),
            (7, -61, 0, PitInput::DASH),
            (26, 0, 0, PitInput::ATTACK),
            (18, -80, -127, 0),
            (30, 0, 0, PitInput::ATTACK),
            (1, 0, 0, PitInput::INTERACT),
        ] {
            frames.extend(vec![vec![steer as u8, gas as u8, flags as u8]; steps]);
        }
        streams.push(Stream {
            name: format!("Coppercross ride {}", v.drive.kind().unwrap().name()),
            earth: None,
            told: Some(
                PiecesReport {
                    seed: DEFAULT_SEED,
                    x: 20,
                    y: -60,
                    parking: inventory.pack(),
                    ..Default::default()
                }
                .encode_context(),
            ),
            context: context(20, -60),
            start: start(x, y),
            inputs: pit_frames(frames, v.drive.id() as u32),
        });
    }
    // Cross the pavement diagonally onto the apron outside the shops.
    let drive = street::Drive::new(inventory.0[0].drive.id(), 0.12, 0.);
    let [u, w] = drive.axis();
    streams.push(Stream {
        name: "Coppercross pavement crossing".into(),
        earth: None,
        told: Some(
            PiecesReport {
                seed: market.seed,
                x: market.x,
                y: market.y,
                parking: street::Parking(inventory.0[1..].to_vec()).pack(),
                ..Default::default()
            }
            .encode_context(),
        ),
        context: market.encode_context(),
        start: state_bytes(&canonicalize(PitState {
            x: 8.,
            y: 2.057,
            vx: 14. * u,
            vy: 14. * w,
            drive: drive.0,
            travel: street::WHEELS,
            ..Default::default()
        })),
        inputs: pit_frames(vec![vec![0, 0, 0]; 21], 121),
    });
    // Stacked stairwells, then the same route after removing the floor.
    use game_sim::mobpit::city;
    let lots = city::buildings(DEFAULT_SEED, (20, -60));
    let hall = lots.iter().find(|b| b.trade == city::Trade::Hall).unwrap();
    let mut damage = city::Damage::default();
    for _ in 0..3 {
        assert!(damage.strike(&lots, [11., 11., hall.floor(1) - 0.1], 1));
    }
    for (name, level, city) in [
        ("guild stair", 0, Vec::new()),
        ("upper stair", 3, Vec::new()),
        ("falling through a breach", 3, damage.bytes().to_vec()),
    ] {
        let flight = hall.stair(level);
        let [x, y] = hall.point(flight.center(), flight.start + 0.7);
        streams.push(Stream {
            name: format!("Coppercross {name}"),
            earth: None,
            told: Some(
                PiecesReport {
                    seed: DEFAULT_SEED,
                    x: 20,
                    y: -60,
                    city,
                    ..Default::default()
                }
                .encode_context(),
            ),
            start: state_bytes(&canonicalize(PitState {
                x,
                y,
                z: flight.base,
                ..Default::default()
            })),
            context: context(20, -60),
            inputs: pit_frames(vec![vec![0, (-127i8) as u8, 0]; 95], 22),
        });
    }
    let mut patterns = std::collections::BTreeSet::new();
    for x in 1..60 {
        let (pattern, _) = room_obstacles(DEFAULT_SEED, (x, 2));
        if pattern == 0 || !patterns.insert(pattern) {
            continue;
        }
        streams.push(Stream {
            name: format!("pit.{x}.2 pattern {pattern}"),
            told: None,
            earth: None,
            start: start(4.5, 4.5),
            context: context(x, 2),
            inputs: pit_frames(random(0x51ed ^ x as u32, 1200, 0), x as u32),
        });
    }
    // Rooms with open sides: along a side, into it (out to the passage's
    // end), into a corner and back, with dashes.
    let open_rooms = (2..60)
        .map(|x| (x, 4))
        .filter(|&r| game_sim::mobpit::open_sides(DEFAULT_SEED, r) != 0)
        .take(3);
    for (x, y) in open_rooms {
        let dash = game_sim::arena::BUTTON_DASH;
        let mut frames = Vec::new();
        for (mx, my, buttons, n) in [
            (127i8, 30i8, 0u8, 90usize),
            (127, 0, dash, 20),
            (-127, 127, 0, 90),
            (0, 127, dash, 60),
            (127, 127, 0, 60),
            (-127, -127, dash, 120),
            (0, -127, 0, 120),
        ] {
            frames.extend(std::iter::repeat_n(vec![mx as u8, my as u8, buttons], n));
        }
        streams.push(Stream {
            name: format!("pit.{x}.{y} open sides"),
            told: None,
            earth: None,
            start: start(12.0, 8.0),
            context: context(x, y),
            inputs: pit_frames(frames, x as u32),
        });
    }
    // Rooms with holes: walkers fall in, jumps cross them.
    let holed = (2..60)
        .filter(|&x| !game_sim::mobpit::room_holes(DEFAULT_SEED, (x, 3)).is_empty())
        .take(3);
    for x in holed {
        streams.push(Stream {
            name: format!("pit.{x}.3 holes"),
            told: None,
            earth: None,
            start: start(4.5, 4.5),
            context: context(x, 3),
            inputs: pit_frames(random(0x401e ^ x as u32, 1200, 0), x as u32),
        });
    }
    // At a wall, along it and over it, then through where it is broken. Then in
    // and around a cottage.
    let told = |report: &PiecesReport| Some(report.encode_context());
    let whole = |report: &PiecesReport| {
        told(&PiecesReport {
            damage: Vec::new(),
            loose: Vec::new(),
            ..report.clone()
        })
    };
    let (wall, cottage) = (broken_wall(), broken_cottage());
    for (name, room, at, report) in [
        ("a whole wall", &wall, start(13.2, 6.6), None),
        ("a broken wall", &wall, start(13.2, 6.6), told(&wall)),
        ("a wall again", &wall, start(13.2, 6.6), whole(&wall)),
        ("a cottage", &cottage, start(8.4, 5.6), None),
        ("a hole", &cottage, start(11., 5.6), told(&cottage)),
        ("a door again", &cottage, start(8.4, 5.6), whole(&cottage)),
    ] {
        let mut frames = Vec::new();
        for (mx, my, buttons, n) in [
            (0i8, 127i8, 0u8, 60usize),
            (0, 127, 0x04, 60),
            (127, 60, 0, 40),
            (-127, 60, 0, 80),
            (0, -127, 0x04, 90),
            (-60, -127, 0, 60),
        ] {
            frames.extend(std::iter::repeat_n(vec![mx as u8, my as u8, buttons], n));
        }
        frames.extend(random(0x3a11, 600, 0));
        streams.push(Stream {
            name: name.into(),
            told: report,
            earth: None,
            start: at,
            context: context(room.x, room.y),
            inputs: pit_frames(frames, 9),
        });
    }
    // The loose surface and the dry side of the water line must match
    // on both sides, including when the asphalt has been torn away.
    let mut road = game_sim::mobpit::RoomMovement::new(market);
    assert!(road.excavate([0., 0., 0.]));
    // A newly observed intact market must also replace the crater in
    // the shared prediction, targeting and floor caches.
    for (name, cuts) in [
        ("Coppercross drive through a dry crater", road.cuts().pack()),
        (
            "Coppercross drive after a fresh market observation",
            Vec::new(),
        ),
    ] {
        streams.push(Stream {
            name: name.into(),
            told: Some(
                PiecesReport {
                    seed: market.seed,
                    x: market.x,
                    y: market.y,
                    parking: street::Parking::default().pack(),
                    ..Default::default()
                }
                .encode_context(),
            ),
            earth: Some(
                EarthReport {
                    seed: market.seed,
                    x: market.x,
                    y: market.y,
                    cuts,
                }
                .encode_context(),
            ),
            context: market.encode_context(),
            start: state_bytes(&canonicalize(PitState {
                x: -5.,
                y: 0.,
                vx: 8.,
                drive: street::Drive::new(121, 0., 0.).0,
                travel: street::WHEELS,
                ..Default::default()
            })),
            inputs: pit_frames(vec![vec![0, 127, 0]; 35], 121),
        });
    }
    for (name, report) in [
        ("across a flooded crater", crater()),
        (
            "a fresh copy of the same room",
            EarthReport {
                seed: DEFAULT_SEED,
                ..Default::default()
            },
        ),
    ] {
        streams.push(Stream {
            name: name.into(),
            told: None,
            earth: Some(report.encode_context()),
            start: start(7., -5.),
            context: context(0, 0),
            inputs: pit_frames(vec![vec![0, 127, 0]; 150], 1),
        });
    }
    streams
}

fn crater() -> EarthReport {
    use game_sim::mobpit::{PitRoomContext, RoomMovement, DEFAULT_SEED};
    let mut room = RoomMovement::new(PitRoomContext {
        seed: DEFAULT_SEED,
        x: 0,
        y: 0,
    });
    for _ in 0..2 {
        let z = room.terrain().surface(7., 0.).unwrap().0;
        assert!(room.excavate([7., 0., z]));
    }
    EarthReport {
        seed: DEFAULT_SEED,
        cuts: room.cuts().pack(),
        ..Default::default()
    }
}

fn earth_reports() -> Vec<EarthReport> {
    let mut report = crater();
    let mut args = Vec::new();
    for (x, y) in content_cells() {
        report.x = x;
        report.y = y;
        args.push(report.clone());
        args.push(EarthReport {
            cuts: vec![0xff, 0xff, 1, 33],
            ..report
        });
        args.push(EarthReport {
            cuts: Vec::new(),
            ..report
        });
    }
    args
}

fn tell_earth_args() -> Vec<Vec<u8>> {
    earth_reports()
        .into_iter()
        .map(|report| report.encode_context())
        .collect()
}

/// Follow the changing shoreline of the pond at the south wall of the
/// origin room, including one truncated update and a return to natural water.
fn tell_pools_args() -> Vec<Vec<u8>> {
    use game_sim::mobpit::{
        drainage::BASIN, earth::Runoff, PitRoomContext, RoomMovement, DEFAULT_SEED,
    };
    let ctx = PitRoomContext {
        seed: DEFAULT_SEED,
        x: 0,
        y: 0,
    };
    let mut room = RoomMovement::new(ctx);
    let [x, y] = [11.5, -18.];
    let z = room.terrain().surface(x, y).unwrap().0;
    assert!(room.excavate([x, y, z]));
    let mut water = Runoff::default();
    let level = |_| BASIN.level();
    water.recut(&mut room, level);
    let report = |pools| {
        PoolReport {
            seed: ctx.seed,
            x: ctx.x,
            y: ctx.y,
            pools,
        }
        .encode_context()
    };
    let mut args = Vec::new();
    for _ in 0..64 {
        args.push(report(water.packet().to_vec()));
        water.advance(&mut room, level);
    }
    let mut partial = water.packet().to_vec();
    partial.pop();
    args.push(report(partial));
    args.push(report(Vec::new()));
    args
}

const OLD_WOOD: game_sim::mobpit::PitRoomContext = game_sim::mobpit::PitRoomContext {
    seed: game_sim::mobpit::DEFAULT_SEED,
    x: 4,
    y: 0,
};

fn ramp() -> EarthReport {
    let road = game_sim::mobpit::RoomMovement::new(OLD_WOOD);
    let plan = road
        .plan_bore([4.5, 4.5, 0.], [-1., 0., 0.], false, &road.colliders())
        .expect("Old Wood ramp");
    EarthReport {
        seed: OLD_WOOD.seed,
        x: OLD_WOOD.x,
        y: OLD_WOOD.y,
        cuts: plan.cuts.pack(),
    }
}

fn survey_earth_args() -> Vec<Vec<u8>> {
    earth_reports()
        .into_iter()
        .chain([ramp()])
        .map(|report| SurveyRequest { report, first: 0 }.encode_context())
        .collect()
}

/// Start each client projection with the same published gallery. A pristine
/// room would only exercise the camera's early return.
fn gallery_trace<F: GamePure>(args: Vec<Vec<u8>>) -> Value {
    let report = ramp();
    let packed = report.encode_context();
    call_bytes::<TellEarthFn>(&packed).unwrap();
    let mut trace = pure_trace::<F>(args);
    trace["earth"] = json!(hex(&packed));
    game_sim::mobpit::earth::tell_earth(&EarthReport {
        cuts: Vec::new(),
        ..report
    });
    trace
}

fn tunnel_args() -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    for aspect in [0.56, 1., 1.78, 2.4] {
        for (x, z) in [(-1.5, -2.05), (-1.5, 0.75), (4.5, 0.75)] {
            for (dx, dy) in game_sim::mobpit::ring_dirs(16) {
                args.push(
                    TunnelOrbit {
                        room: OLD_WOOD,
                        x,
                        y: 4.5,
                        z,
                        dx: dx * 8.,
                        dy: dy * 8.,
                        dz: 6.,
                        aspect,
                    }
                    .encode_context(),
                );
            }
        }
    }
    args
}

fn marker_args() -> Vec<Vec<u8>> {
    use game_sim::mobpit::{FloorPatch, MarkerPatch};
    let mut args = floor_patch_args(|patch| {
        MarkerPatch {
            patch,
            feet: 0.,
            mob_height: 1.5,
        }
        .encode_context()
    });
    let patch = FloorPatch {
        seed: OLD_WOOD.seed,
        room_x: OLD_WOOD.x,
        room_y: OLD_WOOD.y,
        x: -1.5,
        y: 4.5,
        radius: 2.6,
        rings: 6,
        segments: 64,
    };
    for feet in [-2.8, 0.] {
        for mob_height in [0., 0.9, 1.5, 2., 2.8] {
            args.push(
                MarkerPatch {
                    patch,
                    feet,
                    mob_height,
                }
                .encode_context(),
            );
        }
    }
    args
}

/// A wall with a gap in it.
fn broken_wall() -> PiecesReport {
    broken((1, -1), |[x, _, z]| (x - 13.2).abs() < 0.7 && z < 1.9)
}

/// A cottage without a part of its front and of the roof above.
fn broken_cottage() -> PiecesReport {
    broken((2, -2), |[x, y, _]| (x - 11.).abs() < 0.8 && y < 9.)
}

/// Some of the pieces that are gone from a room lie in and around the gap.
fn broken((x, y): (i32, i32), gone: impl Fn([f32; 3]) -> bool) -> PiecesReport {
    let context = game_sim::mobpit::PitRoomContext {
        seed: game_sim::mobpit::DEFAULT_SEED,
        x,
        y,
    };
    let movement = game_sim::mobpit::RoomMovement::new(context);
    let plan = movement.ruin().expect("a wall or a cottage");
    let pieces = plan.built().pieces.into_iter();
    let (gone, standing): (Vec<Piece>, Vec<Piece>) = pieces.partition(|p| gone(p.center(plan)));
    assert!(gone.len() > 10 && !standing.is_empty());
    let mut loose = Vec::new();
    for (i, piece) in gone.into_iter().enumerate().step_by(3) {
        let [x, y, _] = piece.center(plan);
        let i = i as f32;
        let turn = [0.1 * (i % 5.), 0.2, 0.07 * (i % 9.), 0.8];
        let long = turn.iter().map(|v| v * v).sum::<f32>().sqrt();
        let lies = Loose {
            at: [x, y + 0.06 * (i % 23.) - 0.6, 0.12 * (i % 4.)],
            turn: turn.map(|v| v / long),
            pieces: vec![piece],
        };
        wire::pack_loose(plan, &lies, &mut loose);
    }
    PiecesReport {
        seed: context.seed,
        x: context.x,
        y: context.y,
        city: Vec::new(),
        parking: Vec::new(),
        built: Vec::new(),
        damage: wire::pack_damage(plan, &standing).concat(),
        loose,
    }
}

/// Reports about every content room, most of which have nothing, and some
/// that make no sense.
fn tell_pieces_args() -> Vec<Vec<u8>> {
    let mut args = vec![
        broken_wall().encode_context(),
        broken_cottage().encode_context(),
    ];
    let mut rng = Rng(0x0b5e_55ed);
    for (x, y) in content_cells() {
        for long in [0, 37] {
            let mut noise = || (0..long).map(|_| rng.next() as u8).collect();
            let report = PiecesReport {
                built: Vec::new(),
                seed: game_sim::mobpit::DEFAULT_SEED,
                x,
                y,
                city: noise(),
                parking: noise(),
                damage: noise(),
                loose: noise(),
            };
            args.push(report.encode_context());
        }
    }
    args
}

fn pure_trace<F: GamePure>(args: Vec<Vec<u8>>) -> Value {
    let calls: Vec<Value> = args
        .iter()
        .map(|arg| {
            let output = call_bytes::<F>(arg).unwrap_or_else(|e| panic!("{}: {e:?}", F::EXPORT));
            json!({ "arg": hex(arg), "output": hex(&output) })
        })
        .collect();
    json!({ "export": F::EXPORT, "calls": calls })
}

/// Rooms for the content traces: around the origin, far away, the
/// coordinate limits and random ones.
fn content_cells() -> Vec<(i32, i32)> {
    let mut cells = vec![
        (0, 0),
        (-1, 0),
        (1, -1),
        (2, -2),
        (3, -7),
        (20, -60),
        (-12, 5),
        (999_999, -1_000_000),
        (-1_000_000, 1_000_000),
    ];
    let mut rng = Rng(0x5eed_cafe);
    for _ in 0..24 {
        let c = |r: &mut Rng| (r.next() % 2001) as i32 - 1000;
        cells.push((c(&mut rng), c(&mut rng)));
    }
    cells
}

/// `pit_room` for the content cells (as rooms), under two seeds.
fn pit_room_args() -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    for seed in [game_sim::mobpit::DEFAULT_SEED, 0xdead_beef] {
        for (x, y) in content_cells() {
            args.push(game_sim::mobpit::PitRoomContext { seed, x, y }.encode_context());
        }
    }
    args
}

/// Include every orientation and floor count in the market district as
/// well as empty rooms, other seeds and addresses at the edge of the map.
fn city_directory_args() -> Vec<Vec<u8>> {
    use game_sim::mobpit::{PitRoomContext, DEFAULT_SEED};
    let mut args = pit_room_args();
    for x in 18..=22 {
        for y in -62..=-58 {
            if (x, y) != (20, -60) {
                args.push(
                    PitRoomContext {
                        seed: DEFAULT_SEED,
                        x,
                        y,
                    }
                    .encode_context(),
                );
            }
        }
    }
    args
}

/// Probe weather and orchard forecasts through clock wraps, a live dry
/// window, offshore and snowbound rooms, and the signed address limits.
fn weather_survey_args() -> Vec<Vec<u8>> {
    use game_sim::mobpit::{StormQuery, DEFAULT_SEED};
    let mut args = Vec::new();
    for (x, y) in [
        (0, 0),
        (3, -7),
        (-3, 1),
        (4, -17),
        (-7, -12),
        (6, 8),
        (-1_000_000, -1_000_000),
        (1_000_000, 1_000_000),
        (1_000_000, -1_000_000),
        (-1_000_000, 1_000_000),
    ] {
        for second in [
            0,
            191,
            192,
            1_795_000_319,
            1_795_000_320,
            u32::MAX - 10,
            u32::MAX,
        ] {
            args.push(
                StormQuery {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                    second,
                }
                .encode_context(),
            );
        }
    }
    for (x, y) in [(-88, -94), (-16, 16), (-11, -12), (0, 1)] {
        args.push(
            StormQuery {
                seed: DEFAULT_SEED,
                x,
                y,
                second: 1_798_011_322,
            }
            .encode_context(),
        );
    }
    args.push(
        StormQuery {
            seed: 0xdead_beef,
            x: -23,
            y: 17,
            second: 191,
        }
        .encode_context(),
    );
    args
}

/// Proximity wake: positions over the room and its doorway passages (a
/// lattice plus seeded random points, edge values included), with every
/// prior near set.
fn rooms_in_reach_args() -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    let mut rng = 0x00c0_ffeeu32;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng
    };
    for (near, open) in (0..16u8).flat_map(|near| [(near, 0u8), (near, near ^ 0b0101)]) {
        for &(x, y) in &[
            (0.0, 0.0),
            (9.0, 0.0),
            (-9.0, 0.0),
            (0.0, 9.0),
            (0.0, -9.0),
            (1.0, 0.0),
            (21.5, 0.0),
            (18.0, 18.0),
            (-6.0, 11.0),
        ] {
            args.push(game_sim::mobpit::ReachContext { x, y, near, open }.encode_context());
        }
        for _ in 0..4 {
            let x = (next() % 4400) as f32 / 100.0 - 22.0;
            let y = (next() % 4400) as f32 / 100.0 - 22.0;
            args.push(game_sim::mobpit::ReachContext { x, y, near, open }.encode_context());
        }
    }
    args
}

/// Laser shots: from spawn points and the room's centre, in rooms of every
/// pattern, aimed round the compass, level, up and down (off the floor).
fn laser_path_args() -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    for (room_x, room_y) in content_cells() {
        for &(x, y) in &[(4.5f32, 4.5f32), (-4.5, -4.5), (0.0, 5.5), (12.0, -3.0)] {
            for k in 0..8 {
                let (dx, dy) = game_sim::mobpit::RING8_DIRS[k];
                for dz in [0.0f32, 0.25, -0.15] {
                    args.push(
                        game_sim::mobpit::LaserShot {
                            seed: game_sim::mobpit::DEFAULT_SEED,
                            room_x,
                            room_y,
                            x,
                            y,
                            z: 0.6,
                            dx,
                            dy,
                            dz,
                        }
                        .encode_context(),
                    );
                }
            }
        }
    }
    args
}

/// Room terrain: every content room plus a ring of rooms with hills and
/// holes.
fn floor_patch_args(encode: impl Fn(game_sim::mobpit::FloorPatch) -> Vec<u8>) -> Vec<Vec<u8>> {
    let mut args = Vec::new();
    for (room_x, room_y) in content_cells() {
        for &(x, y, radius) in &[
            (0.0f32, 0.0f32, 2.6f32),
            (12.0, -7.5, 3.2),
            (-16.0, 9.0, 1.8),
            (19.875, 0.0, 2.625),
            (0.0, -20.125, 2.625),
        ] {
            args.push(encode(game_sim::mobpit::FloorPatch {
                seed: game_sim::mobpit::DEFAULT_SEED,
                room_x,
                room_y,
                x,
                y,
                radius,
                rings: 6,
                segments: 32,
            }));
        }
    }
    args
}

fn terrain_args() -> Vec<Vec<u8>> {
    let mut rooms = content_cells();
    for x in -3..=3 {
        for y in -3..=3 {
            if !rooms.contains(&(x, y)) {
                rooms.push((x, y));
            }
        }
    }
    rooms
        .into_iter()
        .map(|(x, y)| {
            game_sim::mobpit::PitRoomContext {
                seed: game_sim::mobpit::DEFAULT_SEED,
                x,
                y,
            }
            .encode_context()
        })
        .collect()
}

// The native step test needs the movement streams alone. The parity suite
// asks for the full trace below, including the more expensive world surveys.
fn step_traces() -> [Value; 1] {
    [trace::<PitStep>(pit_streams())]
}

/// Every demo step's and pure function's native trace (see the module docs).
pub fn traces() -> Value {
    json!({
        "abi": distributed_game::prediction::ABI_VERSION,
        "pures": [
            pure_trace::<game_sim::mobpit::PitRoomFn>(pit_room_args()),
            pure_trace::<game_sim::mobpit::FieldGuideFn>(pit_room_args()),
            pure_trace::<game_sim::mobpit::WaysOutFn>(pit_room_args()),
            pure_trace::<game_sim::mobpit::city::CityDirectoryFn>(city_directory_args()),
            pure_trace::<game_sim::mobpit::StormChartFn>(weather_survey_args()),
            pure_trace::<game_sim::mobpit::living::DryFuelFn>(weather_survey_args()),
            pure_trace::<game_sim::mobpit::RoomsInReachFn>(rooms_in_reach_args()),
            pure_trace::<game_sim::mobpit::LaserPathFn>(laser_path_args()),
            pure_trace::<game_sim::mobpit::RoomTerrainFn>(terrain_args()),
            pure_trace::<TellPiecesFn>(tell_pieces_args()),
            pure_trace::<TellEarthFn>(tell_earth_args()),
            pure_trace::<TellPoolsFn>(tell_pools_args()),
            pure_trace::<SurveyEarthFn>(survey_earth_args()),
            gallery_trace::<TunnelViewFn>(tunnel_args()),
            pure_trace::<game_sim::mobpit::FloorPatchFn>(floor_patch_args(|patch| patch.encode_context())),
            gallery_trace::<game_sim::mobpit::MarkerPatchFn>(marker_args()),
        ],
        "steps": step_traces(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traces_cover_every_step_and_collide() {
        for step in step_traces() {
            for stream in step["streams"].as_array().unwrap() {
                assert_eq!(
                    stream["inputs"].as_array().unwrap().len(),
                    stream["states"].as_array().unwrap().len()
                );
            }
        }
    }
}
