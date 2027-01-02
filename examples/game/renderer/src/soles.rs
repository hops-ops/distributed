//! Feet and the floor: what a movement does to the soles that a player sees.
use crate::locomotion::{Motion, Sample};
use crate::motion_bank::{Clip, Clip::*};
use crate::performance::Performance;
use crate::rig_fixture::{player, Figure, Part, Pose};

const NAMES: [&str; 2] = ["kael", "lyra"];

/// Bare feet, and the largest boots.
fn soles(figure: &Figure) -> [Part; 2] {
    ["Body_24", "feet_6_Leather"].map(|part| figure.part(part).below(0.05))
}

/// The lowest point of each, in millimetres above the floor.
fn lowest(figure: &Figure, soles: &[Part; 2], pose: &Pose) -> [f64; 2] {
    soles.each_ref().map(|part| {
        let points = figure.wear(part, pose, &[]);
        1000. * points.iter().map(|p| p.y).fold(f64::INFINITY, f64::min)
    })
}

#[test]
fn nobody_sinks_into_the_floor_on_the_spot() {
    // A jump is shown from .45 of its first clip on, and a walk has a test of its own.
    let clips: [(Clip, f64); 7] = [
        (Idle, 0.),
        (Guard, 0.),
        (Takeoff, 0.45),
        (Land, 0.),
        (Strike, 0.),
        (Recover, 0.),
        (Hit, 0.),
    ];
    for name in NAMES {
        let figure = Figure::read(name);
        let soles = soles(&figure);
        for (clip, from) in clips {
            for i in 0..=30 {
                let phase = from + (1. - from) * f64::from(i) / 30.;
                let low = lowest(&figure, &soles, &figure.stand(&clip.sample(phase)));
                let [bare, boot] = low;
                let when = format!("{name} in {clip:?} at {phase:.2}");
                assert!(bare > -2.5, "{when}: a bare foot is {:.1} mm in", -bare);
                assert!(boot > -7., "{when}: a boot is {:.1} mm in", -boot);
            }
        }
    }
}

#[test]
fn nobody_walks_with_a_foot_in_the_floor() {
    for name in NAMES {
        let figure = Figure::read(name);
        let soles = soles(&figure);
        let (_, rest, legs) = player(name);
        let long = legs[0].length();
        let scale = rest.y / 0.9652;
        for speed in [1.2, 2., 3., 4., 5.] {
            for turn in 0..8 {
                let mut motion = Motion::default();
                let (sin, cos) = (f64::from(turn) * std::f64::consts::FRAC_PI_4).sin_cos();
                let step = || Sample {
                    distance: speed / 60.,
                    velocity: [speed * cos, speed * sin],
                    face: 0.,
                    held: false,
                    grounded: true,
                    attacking: false,
                    replica: true,
                    strike: false,
                };
                for _ in 0..90 {
                    motion.advance(step(), 1. / 60., long);
                }
                let mut gait = motion.gait(long);
                for i in 0..40 {
                    gait.phase = f64::from(i) / 40.;
                    let mut body = Idle.sample(0.);
                    body.hips = (gait.pelvis(rest) - rest) / scale;
                    Performance::default().compose(&mut body, &gait, 1., 0., 0., 0.);
                    let hips = rest + body.hips * scale;
                    let facing = body.q[0];
                    let (right, left) = body.q.split_at_mut(18);
                    for (leg, joints) in legs.iter().zip([&mut right[14..], left]) {
                        let joints = joints.first_chunk_mut().unwrap();
                        leg.plant(joints, leg.target(&gait, rest), hips, facing, rest, 0.);
                    }
                    let [bare, boot] = lowest(&figure, &soles, &figure.stand(&body));
                    let phase = gait.phase;
                    let when = format!("{name} at {speed} m/s, {}°, {phase:.2}", 45 * turn);
                    assert!(bare > -1., "{when}: a bare foot is {:.1} mm in", -bare);
                    // A boot goes 20 mm further out than the foot, and bends where that does.
                    assert!(boot > -16., "{when}: a boot is {:.1} mm in", -boot);
                }
            }
        }
    }
}
