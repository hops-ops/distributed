//! Rounds in flight: the one gravity step every round takes,
//! in the room and in each client (`client/src/mobpit/arms/flight.ts` mirrors
//! it, and `client/tests/flight-cases.json` holds the paths both must trace),
//! and how much of a round is left after it passes through something.
//!
//! A round leaves at its weapon's muzzle speed along the line it was sent and
//! falls from there: no drag, gravity 9.81 m/s², stepped at the room's tick of
//! 1/30 s by semi-implicit Euler (velocity first, then position). Each step is
//! a straight chord, and a chord is swept, never point-sampled, so no round is
//! fast enough to step through a plank or a body between two ticks.
//!
//! The sights agree with the path at the muzzle (a zero of 0 m for every
//! weapon): the round leaves along the line the reticle marks and falls below
//! it by about g·x²/(2·v²) after x metres (`drop_at`). A zero further out would
//! be a fixed raise of the launch line, applied alike here and in the client
//! before the first step; no weapon has one.
use super::surface::{Stuff, Surface};

/// Seconds a round flies between two looks at it: the room's tick.
pub const STEP: f32 = 1. / 30.;
/// Metres a second squared, straight down (z is up).
pub const GRAVITY: f32 = 9.81;

/// Where a round is and how fast it goes, room frame (x east, y north, z up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub at: [f32; 3],
    pub velocity: [f32; 3],
}

impl Flight {
    /// A round leaving `from` along the unit `dir` at `speed` m/s.
    pub fn launch(from: [f32; 3], dir: [f32; 3], speed: f32) -> Self {
        Flight {
            at: from,
            velocity: dir.map(|d| d * speed),
        }
    }

    /// One step: the velocity takes gravity, then the round moves by the new
    /// velocity. Returns the chord flown, from where it was to where it is.
    pub fn step(&mut self) -> [[f32; 3]; 2] {
        let from = self.at;
        self.velocity[2] -= GRAVITY * STEP;
        self.at = [
            from[0] + self.velocity[0] * STEP,
            from[1] + self.velocity[1] * STEP,
            from[2] + self.velocity[2] * STEP,
        ];
        [from, self.at]
    }
}

/// The path a round leaving `from` along `dir` at `speed` traces over its
/// `range` (metres along the path): the launch point, then each step's end,
/// the last cut where the range runs out.
pub fn path(from: [f32; 3], dir: [f32; 3], speed: f32, range: f32) -> Vec<[f32; 3]> {
    let mut flight = Flight::launch(from, dir, speed);
    let (mut points, mut flown) = (vec![from], 0.);
    while flown < range && speed > 0. {
        let [a, b] = flight.step();
        let length = distance(a, b);
        if flown + length >= range {
            let k = (range - flown) / length;
            points.push(lerp(a, b, k));
            break;
        }
        flown += length;
        points.push(b);
    }
    points
}

/// How far below the launch line a level round has fallen once it has
/// travelled `across` metres over the ground, by the step above (slightly more
/// than g·t²/2, because each step takes gravity before it moves).
pub fn drop_at(speed: f32, across: f32) -> f32 {
    let mut flight = Flight::launch([0.; 3], [1., 0., 0.], speed);
    loop {
        let [a, b] = flight.step();
        if b[0] >= across {
            let k = (across - a[0]) / (b[0] - a[0]);
            return -lerp(a, b, k)[2];
        }
    }
}

/// Seconds a round takes to cover `across` metres over the ground.
pub fn travel(speed: f32, across: f32) -> f32 {
    across / speed
}

/// The most surfaces and bodies one round passes through: a third always stops it.
pub const PASSES: u8 = 2;
/// What passing through a body costs a round, in its weapon's penetration
/// (millimetres of timber): about a torso's breadth of flesh and bone.
pub const BODY: f32 = 150.;

/// What passing through a tagged surface costs, in millimetres of timber,
/// or nothing when it cannot be passed: stone, earth and water always stop a
/// round, and so does anything tagged without a thickness (solid, or thick).
/// Steel resists thirty times what timber does: two millimetres of sheet
/// cost as much as sixty of timber.
pub fn cost(surface: Surface) -> Option<f32> {
    let mm = f32::from(surface.thickness);
    match surface.stuff {
        _ if surface.thickness == 0 => None,
        Stuff::Wood => Some(mm),
        Stuff::Metal => Some(mm * 30.),
        Stuff::Flesh => Some(mm),
        Stuff::Stone | Stuff::Earth | Stuff::Water => None,
    }
}

/// What a round has left to pass through things with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pierce {
    /// Its weapon's penetration, and what is left of it.
    pub full: f32,
    pub left: f32,
    /// Surfaces and bodies passed so far.
    pub passed: u8,
}

impl Pierce {
    pub fn new(penetration: f32) -> Self {
        Pierce {
            full: penetration,
            left: penetration,
            passed: 0,
        }
    }

    /// Try to pass through something that costs `cost` (`None`: it cannot be
    /// passed). True when the round goes on, which spends the cost; a third
    /// surface, or anything costing all that is left or more, stops it.
    pub fn through(&mut self, cost: Option<f32>) -> bool {
        match cost {
            Some(c) if self.passed < PASSES && c < self.left => {
                self.left -= c;
                self.passed += 1;
                true
            }
            _ => false,
        }
    }

    /// The share of its damage a round still carries: what is left of its penetration.
    pub fn share(&self) -> f32 {
        if self.full <= 0. {
            1.
        } else {
            (self.left / self.full).clamp(0., 1.)
        }
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1]).hypot(b[2] - a[2])
}

fn lerp(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobpit::arms::loadouts::Ballistics;
    use crate::mobpit::arms::regions::{regions, Stance};

    const RIFLE: u8 = 3;

    /// Sweep a round's chords against a body standing on `feet`: the first capsule struck, if any.
    fn strikes(
        from: [f32; 3],
        dir: [f32; 3],
        speed: f32,
        range: f32,
        feet: impl Fn(f32) -> [f32; 3],
        facing: f32,
    ) -> Option<usize> {
        let shape = regions(Stance::Standing, 1.74, facing);
        let mut flight = Flight::launch(from, dir, speed);
        let mut time = 0.;
        let mut flown = 0.;
        while flown < range {
            let [a, b] = flight.step();
            time += STEP;
            let length = distance(a, b);
            let d = [
                (b[0] - a[0]) / length,
                (b[1] - a[1]) / length,
                (b[2] - a[2]) / length,
            ];
            if let Some(s) = shape.meet(feet(time), a, d, length) {
                return Some(s.capsule);
            }
            flown += length;
        }
        None
    }

    fn toward(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
        let n = distance(from, to);
        [
            (to[0] - from[0]) / n,
            (to[1] - from[1]) / n,
            (to[2] - from[2]) / n,
        ]
    }

    /// The centre of the torso and of the head of a standing body on `feet`.
    fn torso(feet: [f32; 3]) -> [f32; 3] {
        let c = regions(Stance::Standing, 1.74, 0.).capsules[1];
        [
            feet[0] + (c.a[0] + c.b[0]) / 2.,
            feet[1] + (c.a[1] + c.b[1]) / 2.,
            feet[2] + (c.a[2] + c.b[2]) / 2.,
        ]
    }
    fn head(feet: [f32; 3]) -> [f32; 3] {
        let c = regions(Stance::Standing, 1.74, 0.).capsules[0];
        [
            feet[0] + (c.a[0] + c.b[0]) / 2.,
            feet[1] + (c.a[1] + c.b[1]) / 2.,
            feet[2] + (c.a[2] + c.b[2]) / 2.,
        ]
    }

    #[test]
    fn a_step_takes_gravity_then_moves() {
        let mut f = Flight::launch([0., 0., 1.5], [1., 0., 0.], 300.);
        let [a, b] = f.step();
        assert_eq!(a, [0., 0., 1.5]);
        assert!((b[0] - 10.).abs() < 1e-5);
        assert!((b[2] - (1.5 - GRAVITY * STEP * STEP)).abs() < 1e-6);
        // A path is cut where its range runs out, measured along it.
        let p = path([0.; 3], [1., 0., 0.], 300., 25.);
        assert_eq!(p.len(), 4);
        let along: f32 = p.windows(2).map(|w| distance(w[0], w[1])).sum();
        assert!((along - 25.).abs() < 1e-3, "{along}");
    }

    #[test]
    fn holdover_at_300_m() {
        // A standing body 300 m off, turned to the shooter, the eye level with its chest. Aimed straight
        // at the centre of the torso, the round falls under it; aimed at the head, it falls under that too.
        let rifle = Ballistics::of(RIFLE).unwrap();
        let (speed, range) = (rifle.speed, rifle.range);
        let feet = [300., 0., 0.];
        let eye = [0., 0., torso(feet)[2]];
        let facing = std::f32::consts::PI;
        let drop = drop_at(speed, 300.);
        assert!(drop > 0.75, "the rifle falls {drop} m over 300 m");
        for (aim, part) in [(torso(feet), 1), (head(feet), 0)] {
            let straight = strikes(eye, toward(eye, aim), speed, range, |_| feet, facing);
            assert_ne!(
                straight,
                Some(part),
                "aimed dead on {part}, the round falls below it: {straight:?}"
            );
            // Held over by the drop, it strikes what it was aimed at.
            let over = [aim[0], aim[1], aim[2] + drop];
            assert_eq!(
                strikes(eye, toward(eye, over), speed, range, |_| feet, facing),
                Some(part),
                "held over at {part}"
            );
        }
        // Aimed at the head without holdover, the round lands on the torso or lower: never the head.
        let low = strikes(eye, toward(eye, head(feet)), speed, range, |_| feet, facing);
        assert!(low != Some(0), "{low:?}");
    }

    #[test]
    fn lead_on_a_crossing_target() {
        // The same body walking north across the line at 3 m/s. Held over, aimed at where it is when the round
        // leaves, the round passes behind it: no capsule at all. Led by the travel time, it strikes the torso.
        let rifle = Ballistics::of(RIFLE).unwrap();
        let (speed, range) = (rifle.speed, rifle.range);
        let pace = 3.;
        let start = [300., 0., 0.];
        let feet = |t: f32| [start[0], start[1] + pace * t, start[2]];
        let eye = [0., 0., torso(start)[2]];
        let drop = drop_at(speed, 300.);
        let held = |at: [f32; 3]| [at[0], at[1], at[2] + drop];
        // Turned to its walk, so its side is to the shooter.
        let facing = std::f32::consts::FRAC_PI_2;
        let behind = strikes(
            eye,
            toward(eye, held(torso(start))),
            speed,
            range,
            feet,
            facing,
        );
        assert_eq!(
            behind, None,
            "without lead the round passes behind the walker"
        );
        // The time the round takes over 300 m, by its steps: lead by that.
        let mut f = Flight::launch(eye, toward(eye, held(torso(start))), speed);
        let mut time = 0.;
        loop {
            let [a, b] = f.step();
            if b[0] >= 300. {
                time += STEP * (300. - a[0]) / (b[0] - a[0]);
                break;
            }
            time += STEP;
        }
        let lead = [start[0], start[1] + pace * time, start[2]];
        assert!(pace * time > 1.0, "the lead is {} m", pace * time);
        assert_eq!(
            strikes(
                eye,
                toward(eye, held(torso(lead))),
                speed,
                range,
                feet,
                facing
            ),
            Some(1),
            "led, the torso"
        );
    }

    #[test]
    fn a_third_surface_always_stops_a_round_and_stone_never_passes() {
        let wood = Surface::thin(Stuff::Wood, 25);
        let mut p = Pierce::new(450.);
        assert!(p.through(cost(wood)) && p.through(Some(BODY)));
        assert!(
            !p.through(cost(wood)),
            "a third surface stops it, however thin"
        );
        assert!(
            !Pierce::new(450.).through(cost(Surface::thin(Stuff::Stone, 5))),
            "stone stops it"
        );
        assert!(
            !Pierce::new(450.).through(cost(Surface::thin(Stuff::Earth, 5))),
            "earth stops it"
        );
        assert!(
            !Pierce::new(450.).through(cost(Surface::new(Stuff::Metal))),
            "untagged thickness is solid"
        );
        // Sheet steel passes; a 20 mm plate does not.
        assert!(Pierce::new(450.).through(cost(Surface::thin(Stuff::Metal, 2))));
        assert!(!Pierce::new(450.).through(cost(Surface::thin(Stuff::Metal, 20))));
        // A plank leaves less to wound with.
        let mut p = Pierce::new(300.);
        assert!(p.through(cost(Surface::thin(Stuff::Wood, 50))));
        assert!(p.share() < 1. && p.share() > 0.5, "{}", p.share());
    }

    /// The paths the client's step must trace within 5 cm (`client/tests/flight-cases.json`,
    /// `mobpit-armory.test.mjs::client_and_room_paths_agree_within_five_centimetres`): each case's
    /// launch, and every point of the room's path to the end of its range, to the tenth of a millimetre.
    /// `FLIGHT_CASES=write` rewrites the file after a deliberate change to the step.
    #[test]
    fn the_shared_flight_cases_are_the_rooms_own_paths() {
        let cases: [(u8, [f32; 3], [f32; 3]); 7] = [
            (3, [0., 0., 1.5], [1., 0., 0.]),
            (2, [4., -2., 55.9], [0.6, 0.78, 0.17]),
            (4, [-28., 36., 55.9], [0.999, 0., -0.0447]),
            (5, [1., 1., 1.], [1., 1., 0.]),
            (3, [10., 20., 30.], [0., 1., 1.]),
            (4, [0., 0., 100.], [0.2, -0.3, -0.932]),
            (9, [0., 0., 1.5], [1., 0., 0.2]),
        ];
        let f = |v: f32| format!("{:.4}", v);
        let v3 = |p: [f32; 3]| format!("[{}, {}, {}]", f(p[0]), f(p[1]), f(p[2]));
        let mut out = String::from("[\n");
        for (i, &(slot, from, dir)) in cases.iter().enumerate() {
            let b = Ballistics::of(slot).unwrap();
            let n = distance([0.; 3], dir);
            let dir = dir.map(|d| d / n);
            let points: Vec<String> = path(from, dir, b.speed, b.range)
                .into_iter()
                .map(v3)
                .collect();
            let unit = format!("[{:.7}, {:.7}, {:.7}]", dir[0], dir[1], dir[2]);
            out += &format!(
                "\t{{\"slot\": {slot}, \"from\": {}, \"dir\": {unit}, \"speed\": {}, \"range\": {}, \"points\": [{}]}}{}\n",
                v3(from),
                b.speed,
                b.range,
                points.join(", "),
                if i + 1 < cases.len() { "," } else { "" }
            );
        }
        out += "]\n";
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../client/tests/flight-cases.json"
        );
        if std::env::var("FLIGHT_CASES").as_deref() == Ok("write") {
            std::fs::write(file, &out).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(file).unwrap_or_default(),
            out,
            "the room's paths changed: FLIGHT_CASES=write to accept"
        );
    }

    /// The table the report gives the owner: speed, penetration, the drop at 25, 50, 100 and 300 m (cm),
    /// and how far a round goes in one tick, beyond which it lands on a later tick.
    #[test]
    fn every_firearm_but_the_lance_flies() {
        let rocket = Ballistics::of(9).unwrap();
        assert!((60. ..110.).contains(&rocket.speed), "a rocket is seen");
        for slot in [2, 3, 4, 5, 8] {
            let b = Ballistics::of(slot).unwrap();
            if b.bounces > 0 {
                assert_eq!(
                    (b.speed, b.penetration),
                    (0., 0.),
                    "the lance stays instant"
                );
                continue;
            }
            assert!((300. ..1000.).contains(&b.speed), "slot {slot}");
            let drops: Vec<String> = [25., 50., 100., 300.]
                .iter()
                .map(|&x| format!("{:.1}", drop_at(b.speed, x) * 100.))
                .collect();
            println!(
                "slot {slot}: {} m/s, penetration {}, drop cm at 25/50/100/300 m {}, one tick {:.1} m",
                b.speed,
                b.penetration,
                drops.join("/"),
                b.speed * STEP
            );
        }
    }
}
