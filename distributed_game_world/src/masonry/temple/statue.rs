//! The god of the temple: a woman in a heavy robe, half as large again as life.
//! She stands on one leg, and the knee of the other one presses through the
//! cloth. Her head and her forearms broke off long ago.
//!
//! x is to her left, y to her back, and z up from the slab that she stands on (mm).
use super::{roll, Form, Marble, Relief, Seat, DRUM, STATUARY};
use std::{
    f32::consts::{FRAC_PI_2, PI, TAU},
    sync::LazyLock,
};

/// The middle of each stone, half of what it was cut from, and where it begins
/// and ends. Those of her body lie on each other, and her arms are pegged to it,
/// as they were carved apart.
const STONES: [[i16; 5]; 8] = [
    [0, 0, 390, 0, 420],
    [0, 0, 370, 420, 820],
    [0, 0, 350, 820, 1190],
    [0, 0, 350, 1190, 1560],
    [0, 0, 260, 1560, 2034],
    [0, 0, 150, 2034, 2130],
    [-SIDE - ARM, 12, ARM, 1668, 2004],
    [SIDE + ARM, -14, ARM, 1776, 2030],
];
/// How far her sides are from her axis where an arm is on them, and half of what
/// an arm measures.
const SIDE: i16 = 184;
const ARM: i16 = 72;
/// The slab.
const SLAB: [i16; 3] = [860, 780, 90];

static RELIEFS: LazyLock<[Relief; 8]> = LazyLock::new(|| {
    STONES.map(|[x, _, half, low, high]| {
        // On a joint each stone shows its own side of it.
        let [low, high] = [f32::from(low) + 0.5, f32::from(high) - 0.5];
        Relief::of(|turn, up| {
            let z = low + (high - low) * up;
            let far = match x {
                0 => side(turn, z),
                _ => arm(turn, [z - low, high - z], f32::from(x.signum())),
            };
            far / f32::from(half)
        })
    })
});

/// Her stones on their slab, whose middle is there.
pub fn stones([x, y, z]: [i16; 3]) -> impl Iterator<Item = Seat> {
    let [wide, deep, high] = SLAB;
    let slab = Seat::new([x - wide / 2, y - deep / 2, z], SLAB, Marble).form(Form::Round {
        profile: &DRUM,
        flutes: 0,
    });
    let stones = STONES.iter().zip(RELIEFS.iter());
    let stones = stones.map(move |(&[u, v, half, low, top], relief)| {
        let at = [x + u - half, y + v - half, z + high + low];
        let size = [2 * half, 2 * half, top - low];
        Seat::new(at, size, Marble).form(Form::Carved(relief))
    });
    [slab].into_iter().chain(stones).map(|s| s.paint(STATUARY))
}

type Spot = [f32; 2];

fn ease(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// A value at some heights, and smoothly between them.
fn along(line: &[Spot], z: f32) -> f32 {
    let i = line.partition_point(|p| p[0] <= z).clamp(1, line.len() - 1);
    let ([z0, a], [z1, b]) = (line[i - 1], line[i]);
    mix(a, b, ease(z0, z1, z))
}

/// How far a place is outside of an oval, or less than 0 within it.
fn oval([x, y]: Spot, [u, v]: Spot, [a, b]: Spot) -> f32 {
    (((x - u) / a).hypot((y - v) / b) - 1.) * a.min(b)
}

/// Both, with a hollow this wide where they meet.
fn join(a: f32, b: f32, soft: f32) -> f32 {
    let t = (soft - (a - b).abs()).max(0.) / soft;
    a.min(b) - 0.25 * soft * t * t
}

/// How far a ball reaches at a height that is so far from its middle.
fn ball(r: f32, off: f32) -> f32 {
    (r * r - off * off).max(1.).sqrt()
}

/// From 0 to 1 and back again: a pipe of cloth between two sharp valleys.
fn pipe(at: f32) -> f32 {
    (1. - (2. * at.rem_euclid(1.) - 1.).powi(2)).max(0.).sqrt()
}

/// The skirt with the leg that it lies on, and her feet.
fn skirt(p: Spot, z: f32) -> f32 {
    let wide = along(&[[0., 326.], [420., 292.], [1240., 254.]], z);
    let deep = along(&[[0., 256.], [420., 212.], [1240., 188.]], z);
    // Her feet look out below the hem.
    let hem = 34. * ease(52., 40., z);
    let robe = oval(p, [sway(z), 0.], [wide - hem, deep - hem]);
    let knee = [
        along(&[[0., 172.], [690., 142.], [1240., 70.]], z),
        along(&[[0., -104.], [690., -206.], [1240., -46.]], z),
    ];
    let leg = along(&[[0., 112.], [420., 92.], [690., 90.], [1240., 136.]], z);
    let robe = join(robe, oval(p, knee, [leg; 2]), 52.);
    let foot = |x: f32, y: f32| oval(p, [x, y], [47., 92.]) + 60. * ease(40., 75., z);
    robe.min(foot(-92., -226.)).min(foot(190., -232.))
}

/// What of the robe is folded over, down from her belt.
fn overfold(p: Spot, z: f32) -> f32 {
    let robe = [
        along(&[[1190., 300.], [1390., 268.], [1560., 210.]], z),
        along(&[[1190., 234.], [1390., 208.], [1560., 162.]], z),
    ];
    let thigh = along(&[[1190., 156.], [1500., 60.]], z);
    join(
        oval(p, [sway(z), 0.], robe),
        oval(p, [78., -92.], [thigh; 2]),
        70.,
    )
}

/// Cloth hangs over the belt. Above it are her ribs, shoulders and neck. Her left
/// shoulder is the higher one.
fn chest(p: Spot, z: f32) -> f32 {
    let z = z - 0.07 * p[0] * ease(1700., 1900., z);
    let wide = [
        [1560., 214.],
        [1600., 232.],
        [1660., 212.],
        [1790., 246.],
        [1965., 252.],
        [2008., 204.],
        [2050., 108.],
        [2080., 80.],
        [2130., 76.],
    ];
    let deep = [
        [1560., 166.],
        [1600., 188.],
        [1660., 160.],
        [1790., 162.],
        [1900., 150.],
        [1960., 132.],
        [2030., 104.],
        [2075., 88.],
        [2130., 84.],
    ];
    let mut all = oval(p, [sway(z), 6.], [along(&wide, z), along(&deep, z)]);
    for x in [-98., 98.] {
        let breast = oval(p, [x + sway(z), -96.], [ball(102., z - 1785.); 2]);
        all = join(all, breast + 80. * ease(80., 102., (z - 1785.).abs()), 46.);
    }
    all
}

/// Her hip is over the foot that she stands on, and so is her neck.
fn sway(z: f32) -> f32 {
    along(
        &[
            [0., -10.],
            [900., -34.],
            [1300., -40.],
            [1800., -8.],
            [2100., -14.],
        ],
        z,
    )
}

/// How far folds stand out: so many around her, some wide and some narrow, and
/// none of them as deep as the next.
fn folds(around: f32, count: f32, key: u32) -> f32 {
    let stray = 0.62 * (3. * around + 1.3).sin()
        + 0.36 * (7. * around + 0.4).sin()
        + 0.17 * (13. * around + 2.).sin();
    let at = (around / TAU).rem_euclid(1.) * count + stray + count;
    let own = |k: u32| roll(key, 8 * (at as u32 % count as u32) + k);
    let small = pipe(3. * at + own(3)) - 0.7;
    (0.35 + 0.9 * own(1)) * (pipe(at) - 0.72) + 0.24 * own(2) * small
}

/// How far her side is from her axis in a direction and at a height.
fn side(turn: f32, z: f32) -> f32 {
    let (sin, cos) = turn.sin_cos();
    // From her front to her left.
    let around = (turn + FRAC_PI_2 + PI).rem_euclid(TAU) - PI;
    let near = |at: f32, wide: f32| (-((around - at) / wide).powi(2)).exp();
    // The hem of what is folded over is higher in front, and goes in and out.
    let over = folds(around, 28., 7);
    let hem = 1214. + 74. * near(0.05, 0.62) + 22. * over;
    let body = |p: Spot| {
        if z >= 1560. {
            chest(p, z)
        } else if z >= hem {
            overfold(p, z)
        } else {
            skirt(p, z)
        }
    };
    let mut r = 620.;
    for _ in 0..60 {
        let off = body([r * cos, r * sin]);
        r = (r - off).max(40.);
        if off < 0.2 {
            break;
        }
    }
    let [x, y] = [r * cos, r * sin];
    r += if z >= 1560. {
        let breast = near(0.72, 0.36).max(near(-0.72, 0.36)) * ease(1700., 1760., z);
        let hang = 13. * ease(1900., 1660., z) * folds(around, 34., 9);
        // Between the pins on her shoulders the cloth sags.
        let front = ease(-30., -80., y) * ease(1690., 1780., z) * ease(2050., 2020., z);
        let at = (z - 0.0034 * (x + 8.).powi(2)) / 104.;
        let sags = 13. * (TAU * (at + 0.1 * (TAU * at).sin())).sin();
        mix(
            hang * (1. - 0.75 * breast),
            sags * (1. - 0.45 * breast),
            front,
        ) * ease(2070., 2030., z)
    } else if z >= hem {
        along(&[[1190., 25.], [1450., 15.], [1560., 10.]], z) * over
    } else {
        let tight = near(0.60, 0.40) * ease(150., 560., z);
        let deep = along(&[[0., 46.], [600., 40.], [1240., 24.]], z);
        let around = around + 0.06 * (z / 260. + 2. * around).sin();
        ease(48., 62., z) * deep * (1. - 0.93 * tight) * folds(around, 24., 5)
    };
    if z > 1640. {
        r = r.min(f32::from(SIDE) / cos.abs().max(0.01));
    }
    // Marble chips in scoops, most where it stands out: which way, how high, how
    // far from her axis the bottom of a scoop is, and how flat.
    let scoops = [
        (-0.52, 74., 252., 300.),
        (1.36, 110., 296., 360.),
        (-1.15, 1236., 262., 260.),
        (0.86, 1232., 262., 330.),
    ];
    for (at, high, deep, flat) in scoops {
        let (sin, cos) = f32::sin_cos(around - at);
        let far = deep + flat;
        let rough = 1. + 0.012 * (0.05 * z + 9. * around).sin() + 0.010 * (31. * around).sin();
        let off = (flat * rough).powi(2) - (far * sin).powi(2) - (z - high).powi(2);
        if off > 0. && cos > 0. {
            r = r.min(far * cos - off.sqrt());
        }
    }
    broken(r, turn, 2130. - z)
}

/// What is left of a round thing so far from where it broke off: its edge
/// splintered, more on one side.
fn broken(r: f32, turn: f32, off: f32) -> f32 {
    let lost = 15. + 9. * (turn + 0.6).sin() + 5. * (3. * turn).sin() + 4. * (8. * turn).sin();
    r - lost * (1. - (off / (1.4 * lost)).clamp(0., 1.)).powi(2)
}

/// How far the side of an arm is from its own axis, so far above where it broke
/// off and below the top of its shoulder. It is flat where it lies on her side.
fn arm(turn: f32, [above, below]: [f32; 2], left: f32) -> f32 {
    /// Half of what it is wide there.
    const SEAT: f32 = 52.;
    let half = f32::from(ARM);
    let (sin, out) = (turn.sin(), left * turn.cos());
    // The pinned cloth ends on it.
    let cloth = ease(150., 138., below + 16. * (2. * turn).sin());
    let round = 60. + 12. * ease(0., 240., above) - 5. * (1. - cloth);
    // Its middle is that much closer to her.
    let near = half - (round * round - SEAT * SEAT).sqrt();
    let mut r = (round * round - (near * sin).powi(2)).sqrt() - near * out;
    // Her shoulder slopes away from her neck, and is round to the front and the
    // back.
    r = r.min(half * (0.3 + below / 90.).min(1.).sqrt());
    if out > 0.05 {
        r = r.min((2. * half * (below / 85.).sqrt() - half).max(8.) / out);
    } else if out < -0.05 {
        r = r.min(half / -out);
    }
    broken(r, turn, above).min(half)
}
