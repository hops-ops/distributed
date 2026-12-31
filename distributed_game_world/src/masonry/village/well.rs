//! The well of a village. A small one has a windlass under a roof on two posts, a
//! large one stands in the middle of a shelter on four piers.
use super::pyramid::Pyramid;
use super::roof::{Cover, Roof};
use super::*;
use crate::masonry::{furniture::SACKING, house::chimney::PIPE};
use std::f32::consts::{FRAC_1_SQRT_2, PI};
use Material::{Glasswool, Iron, Oak, Pine};

/// How high the step is that the ring of stones stands on, the ring, how thick that
/// is, and the slabs on it.
const STEP: i16 = GRASS + 45;
const RIM: i16 = GRASS + 560;
const THICK: i16 = 160;
const SLAB: i16 = 90;
const LIP: i16 = 35;
/// Each course has as many stones, half of one aside from those below.
const STONES: i16 = 8;
const POST: i16 = 110;
const HEAD: i16 = GRASS + 1960;
const PLATE: i16 = 140;

/// A bucket and the hoops around it are wider at the top.
static STAVES: [[f32; 2]; 2] = [[0., 0.84], [1., 1.]];
static HOOP: [[f32; 2]; 2] = [[0., 0.982], [1., 1.]];

pub fn well(yard: &mut Yard, village: Village) {
    let side = village.size[0] * MM;
    let region = village.region;
    let middle = [side / 2; 2];
    if side > 1600 {
        shelter(yard, village.size[0], region);
        ring(yard, middle, (side / 5).min(540), stone(region));
        return;
    }
    let out = side / 2 - 45;
    ring(yard, middle, out, stone(region));
    windlass(yard, middle, out + LIP + 12, region);
}

/// A lattice around an upright axis, so far around it: along that way round, up,
/// and out.
fn around(at: [i16; 2], turn: f32) -> Frame {
    let [s, c] = [(0.5 * turn).sin(), (0.5 * turn).cos()];
    Frame {
        at: [0.; 3],
        turn: [FRAC_1_SQRT_2, 0., 0., FRAC_1_SQRT_2],
    }
    .on(&Frame {
        at: [at[0], at[1], 0].map(|v| f32::from(v) * 1e-3),
        turn: [0., 0., s, c],
    })
}

/// Stones around the shaft, slabs on them, and boards over it so that nobody falls
/// in.
fn ring(yard: &mut Yard, at: [i16; 2], out: i16, stone: Material) {
    for x in [at[0] - out, at[0]] {
        for y in [at[1] - out, at[1]] {
            yard.put(0, [[x, y, 0], [x + out, y + out, STEP]], stone);
        }
    }
    let half = PI / f32::from(STONES);
    let sides: Vec<_> = (0..2 * STONES)
        .map(|i| yard.lattice(around(at, f32::from(i) * half)))
        .collect();
    let mut course = |odd: usize, deep: Span, up: Span, what| {
        for on in sides.iter().skip(odd).step_by(2) {
            yard.arc(*on, half, deep, up, what);
        }
    };
    let n = 3;
    for i in 0..n {
        let up = [i, i + 1].map(|i| STEP + (RIM - STEP) * i / n);
        course(i as usize % 2, [out - THICK, out], up, stone);
    }
    let within = out - THICK - LIP;
    course(0, [within, out + LIP], [RIM, RIM + SLAB], stone);
    let far = f32::from(out - 20);
    let [half, wide] = [within + 60, (within + 60) * 2 / 5];
    for i in 0..5 {
        let lo = [at[0] - half, at[1] - half + i * wide, RIM + SLAB];
        let seat = Seat::new(lo, [2 * half, wide - 4, 28], Pine).paint(GREY);
        yard.fit(seat, |[x, y, _]| {
            (x - f32::from(at[0])).hypot(y - f32::from(at[1])) < far
        });
    }
}

/// Two posts beside the ring with a barrel for the rope between them, and a roof.
fn windlass(yard: &mut Yard, [x, y]: [i16; 2], out: i16, region: Region) {
    let size = [2 * x, 2 * y];
    let posts = [[x - out - POST, x - out], [x + out, x + out + POST]];
    for [a, b] in posts {
        let seat = [[a, y - POST / 2, 0], [b, y + POST / 2, HEAD]];
        yard.put(0, seat, Oak).paint = GREY;
    }
    let roof = Roof {
        size,
        top: HEAD,
        rise: 0.95,
        // Their ties lie on the posts, and carry the plates.
        couples: vec![posts[0][0], posts[1][1]],
        over: [posts[0][0] - 190, posts[1][1] + 190],
        eaves: 210,
        timber: 90,
        cover: Cover::flat(region),
    };
    for y in [[0, PLATE], [2 * y - PLATE, 2 * y]] {
        let ends = roof
            .over
            .map(|x| x.clamp(posts[0][0] - 120, posts[1][1] + 120));
        let plate = [[ends[0], y[0], HEAD - PLATE], [ends[1], y[1], HEAD]];
        yard.put(0, plate, Oak).paint = GREY;
    }
    yard.deck(&roof);
    yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.ridge(&roof);
    // Struts from the posts up to the ends of the ties.
    for [a, b] in posts {
        for way in [-1_f32, 1.] {
            let plane = Frame {
                at: [f32::from((a + b) / 2), f32::from(y), 0.].map(|v| v * 1e-3),
                turn: [0., 0., FRAC_1_SQRT_2, FRAC_1_SQRT_2],
            };
            let far = f32::from(y - PLATE - 50);
            let [near, high] = [f32::from(POST / 2), f32::from(HEAD)];
            let ends = [[way * near, high - far], [way * far, high]];
            yard.strut(&plane, ends, [-30, 30], 70, |[u, z]| {
                way * u > near && z < high
            });
        }
    }
    let up = RIM + SLAB + 330;
    let [left, right] = [posts[0][1], posts[1][0]];
    let across = Frame {
        at: [0, y, up].map(|v| f32::from(v) * 1e-3),
        turn: [0., FRAC_1_SQRT_2, 0., FRAC_1_SQRT_2],
    };
    let across = yard.lattice(across);
    let barrel = [[-80, -80, left], [80, 80, right]];
    let barrel = yard.put(across, barrel, Oak);
    barrel.paint = GREY;
    barrel.form = Form::Round {
        profile: &DRUM,
        flutes: 0,
    };
    // A crank on the right, and the bucket on the lid.
    let end = posts[1][1];
    yard.put(
        0,
        [[end, y - 11, up - 11], [end + 60, y + 11, up + 11]],
        Iron,
    );
    let arm = [[end + 60, y - 13, up - 270], [end + 78, y + 13, up + 14]];
    yard.put(0, arm, Iron);
    let grip = [[end + 78, y - 16, up - 268], [end + 215, y + 16, up - 236]];
    yard.put(0, grip, Oak);
    let low = RIM + SLAB + 28;
    let wide = 230;
    let at = x - 60 - yard.roll([0, 60]);
    let turn = yard.chance() - 0.5;
    let on = yard.plan.spot(0, [at, y, low], turn);
    bucket(yard, on, [wide, 215]);
    let rope = [
        [at + wide / 2 + 20, y + 78, low],
        [at + wide / 2 + 36, y + 94, up],
    ];
    yard.put(0, rope, Glasswool).paint = SACKING;
}

/// Staves around a bottom, held by two hoops, with an iron handle.
fn bucket(yard: &mut Yard, on: u16, [wide, tall]: [i16; 2]) {
    let out = |z: i16| 0.5 * f32::from(wide) * Form::wide(&STAVES, f32::from(z) / f32::from(tall));
    const INNER: f32 = 0.86;
    let thick = (1. - INNER) * out(tall);
    yard.plan
        .ring(on, 10, [out(tall), thick], [0, tall], &STAVES, Oak);
    let floor = (out(10) * INNER) as i16 - 1;
    let floor = [[-floor, -floor, 10], [floor, floor, 26]];
    yard.put(on, floor, Oak).form = PIPE;
    for z in [34, tall - 60] {
        yard.plan
            .ring(on, 4, [out(z + 24) + 3., 3.], [z, z + 24], &HOOP, Iron);
    }
    let ear = wide / 2 + 3;
    for x in [-ear - 8, ear] {
        yard.put(on, [[x, -8, tall - 60], [x + 8, 8, tall + 110]], Iron);
    }
    let grip = [[-ear - 8, -6, tall + 110], [ear + 8, 6, tall + 118]];
    yard.put(on, grip, Iron);
}

/// Four piers with plates on them, and a roof that comes to a point.
fn shelter(yard: &mut Yard, side: i16, region: Region) {
    let wide = if side > 40 { 7 } else { 5 };
    let top = 29;
    for x in [0, side - wide] {
        for y in [0, side - wide] {
            pier(yard, [x, y], wide, top, stone(region));
        }
    }
    let mm = side * MM;
    let [a, b] = [(wide * MM - PLATE) / 2, (wide * MM + PLATE) / 2];
    let low = top * MM;
    for y in [[a, b], [mm - b, mm - a]] {
        let seat = [[a, y[0], low], [mm - a, y[1], low + PLATE]];
        yard.put(0, seat, Oak).paint = GREY;
        let seat = [[y[0], b, low], [y[1], mm - b, low + PLATE]];
        yard.put(0, seat, Oak).paint = GREY;
    }
    let roof = Pyramid {
        at: [mm / 2; 2],
        half: mm / 2 - a,
        top: low + PLATE,
        rise: 1.,
        open: 0,
        eaves: 420,
        timber: 100,
        cover: Cover::flat(region),
    };
    yard.frame(&roof);
    yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.corners(&roof);
    yard.finial(&roof);
}

/// Blocks from one bed of a quarry, and two stones in every other course, across
/// those before them, on a foot that is wider, and a slab on top. In cells.
pub fn pier(yard: &mut Yard, [x, y]: [i16; 2], wide: i16, top: i16, stone: Material) {
    let add = |yard: &mut Yard, from: [i16; 3], to: [i16; 3]| {
        let size = std::array::from_fn(|k| to[k] - from[k]);
        yard.add(Seat::rough(from, size, stone).paint(ONE_BED));
    };
    let (mut z, mut course) = (0, 0);
    let slab = top - 2;
    while z < slab {
        let tall = match slab - z {
            left @ ..=4 => left,
            5 => 3,
            // One stone has only so many voxels.
            _ => yard.roll([2, 4.min(MOST as i16 / (wide + 2).pow(2))]),
        };
        let foot = i16::from(z + tall <= 7);
        let [lo, hi] = [[x, y].map(|v| v - foot), [x, y].map(|v| v + wide + foot)];
        let cut = yard.roll([2, wide - 2]);
        match course % 4 {
            1 => {
                add(yard, [lo[0], lo[1], z], [x + cut, hi[1], z + tall]);
                add(yard, [x + cut, lo[1], z], [hi[0], hi[1], z + tall]);
            }
            3 => {
                add(yard, [lo[0], lo[1], z], [hi[0], y + cut, z + tall]);
                add(yard, [lo[0], y + cut, z], [hi[0], hi[1], z + tall]);
            }
            _ => add(yard, [lo[0], lo[1], z], [hi[0], hi[1], z + tall]),
        }
        course += 1;
        z += tall;
    }
    let [lo, hi] = [[x - 1, y - 1, slab], [x + wide + 1, y + wide + 1, top]];
    add(yard, lo, hi);
}
