//! A chimney of bricks, and the stove that heats the house.
use super::*;
use crate::masonry::{
    material::{FIRESIDE, HONED, VESSEL},
    Form, DRUM,
};
use Material::{Brick, Glass, Iron, Slate, Tile};

/// A brick with half of the mortar around it (mm).
const BRICK: [i16; 3] = [203, 102, 68];
/// Its lowest course lies on concrete, as high as the joists.
const FOOT: i16 = BASE + 3 * BRICK[2];

/// Where it stands along the front and along a gable. It is one brick and a half
/// wide, so it passes between two rafters and the joists next to them, and just
/// behind the ridge.
fn stack(house: &House) -> Sheet {
    let [a, d] = [house.inner - 422, house.deep / 2 + 60];
    [[a, d], [a + 305, d + 508]]
}

/// From where to where the slabs under the stove lie along a gable.
pub fn hearth(house: &House) -> [i16; 2] {
    let [_, d] = middle(house);
    [d - 410, d + 410]
}

/// What it stands on.
pub fn footing(house: &House) -> Sheet {
    let stack = stack(house);
    let mut footing = grown(stack, 100);
    footing[0][1] = stack[0][1];
    footing
}

/// What it needs of a floor or a ceiling.
pub fn shaft(house: &House) -> Sheet {
    grown(stack(house), 3)
}

/// The same of the back half of the roof, on the lattice of its rafters.
pub fn vent(house: &House) -> Sheet {
    let [[a, d], [b, e]] = stack(house);
    // It is upright, so it leaves the shingles higher up than it meets the deck.
    let up = |d: i16, w: i16| (house.deep - d) * 5 / 4 + w * 3 / 4;
    [
        [house.long - b - 12, up(e, SIX) - 12],
        [house.long - a + 12, up(d, SIX + 3 * THIN) + 12],
    ]
}

fn grown([lo, hi]: Sheet, by: i16) -> Sheet {
    [lo.map(|v| v - by), hi.map(|v| v + by)]
}

/// One course around a flue. Each side covers one end of the next, the other way
/// round in every other course.
fn ring(front: &Wall, [[a, d], [b, e]]: Sheet, z: i16, odd: bool) -> Vec<Seat> {
    let [long, thick, tall] = BRICK;
    let (near, far) = if odd { (thick, 0) } else { (0, thick) };
    let mut out = Vec::new();
    for (d, near, far) in [(d, near, far), (e - thick, far, near)] {
        let ends = [a + near, b - far];
        out.extend(
            carpentry::parts(ends, (ends[1] - ends[0] + 50) / long)
                .map(|[a, long]| front.seat([a, d, z], [long, thick, tall], Brick)),
        );
    }
    for (a, near, far) in [(b - thick, near, far), (a, far, near)] {
        let ends = [d + near, e - far];
        out.extend(
            carpentry::parts(ends, (ends[1] - ends[0] + 50) / long)
                .map(|[d, long]| front.seat([a, d, z], [thick, long, tall], Brick)),
        );
    }
    out
}

pub fn chimney(house: &House, front: &Wall) -> Vec<Seat> {
    let stack = stack(house);
    let block = |[lo, hi]: Sheet, [z, top]: [i16; 2]| {
        let size = [hi[0] - lo[0], hi[1] - lo[1], top - z];
        front.seat([lo[0], lo[1], z], size, Concrete)
    };
    let mut out = vec![block(footing(house), [0, BASE]), block(stack, [BASE, FOOT])];
    let mut z = FOOT;
    // Below the roof nobody sees it, so blocks do, each as high as three courses.
    let (tall, lift) = (3 * BRICK[2], house.lift());
    let attic = TOP + lift..house.under(stack[1][1]) as i16 + lift;
    // It ends about a metre over the ridge.
    let high = house.under(house.deep / 2) as i16 + lift + 950 - FOOT;
    let end = FOOT + (high / BRICK[2] + 1) * BRICK[2];
    while z < end {
        if attic.contains(&z) && attic.contains(&(z + tall)) {
            out.push(block(stack, [z, z + tall]));
            z += tall;
            continue;
        }
        // Its last courses reach out over the others.
        let left = (end - z) / BRICK[2];
        let out_by = [0, 15, 40, 25].get(left as usize).copied().unwrap_or(0);
        out.extend(ring(front, grown(stack, out_by), z, left % 2 == 1));
        z += BRICK[2];
    }
    out.push(block(grown(stack, 25), [z, z + 60]));
    let ([a, d], wide) = (middle(house), 200);
    let pot = front.seat(
        [a - wide / 2, d - wide / 2, z + 60],
        [wide, wide, 330],
        Tile,
    );
    out.push(pot.form(POT).paint(VESSEL));
    out
}

static NARROW: [[f32; 2]; 4] = [[0., 1.], [0.12, 0.86], [0.85, 0.74], [1., 0.86]];
/// A pot, a pipe, a bowl, and the shade of a lamp.
pub const POT: Form = Form::Round {
    profile: &NARROW,
    flutes: 0,
};
pub const PIPE: Form = Form::Round {
    profile: &DRUM,
    flutes: 0,
};

static WIDENS: [[f32; 2]; 8] = [
    [0., 0.48],
    [0.06, 0.49],
    [0.1, 0.58],
    [0.2, 0.72],
    [0.35, 0.84],
    [0.55, 0.93],
    [0.8, 0.985],
    [1., 1.],
];
pub const BOWL: Form = Form::Round {
    profile: &WIDENS,
    flutes: 0,
};

static SPREADS: [[f32; 2]; 4] = [[0., 1.], [0.15, 0.97], [0.7, 0.45], [1., 0.18]];
pub const SHADE: Form = Form::Round {
    profile: &SPREADS,
    flutes: 0,
};

fn middle(house: &House) -> [i16; 2] {
    let [from, to] = stack(house);
    [0, 1].map(|k| from[k] + (to[k] - from[k]) / 2)
}

/// A stove of iron plates in front of the chimney, on slabs of slate.
pub fn stove(house: &House, front: &Wall) -> Vec<Seat> {
    let mut out = Vec::new();
    let d = middle(house)[1];
    let mut add = |at: [i16; 3], size, material| {
        let paint = match material {
            Iron => CLEAN,
            Glass => FIRESIDE,
            Slate => HONED,
            _ => 0,
        };
        out.push(front.seat(at, size, material).paint(paint));
    };
    let hearth = [stack(house)[0][0] - 2 - 840, hearth(house)[0]];
    for i in 0..4 {
        let at = [hearth[0] + i % 2 * 420, hearth[1] + i / 2 * 410, LEVEL];
        add(at, [420, 410, 20], Slate);
    }
    let (a, d, long, deep, thin) = (hearth[0] + 170, d - 270, 420, 540, 8);
    let (foot, low, high) = (LEVEL + 20, LEVEL + 170, LEVEL + 690);
    for x in [a + 20, a + long - 60] {
        for d in [d + 20, d + deep - 60] {
            add([x, d, foot], [40, 40, low - foot], Iron);
        }
    }
    add([a, d, low], [long, deep, thin], Iron);
    let (low, tall) = (low + thin, high - low - thin);
    for d in [d, d + deep - thin] {
        add([a, d, low], [long, thin, tall], Iron);
    }
    for x in [a, a + long - thin] {
        add([x, d + thin, low], [thin, deep - 2 * thin, tall], Iron);
    }
    add([a - 25, d - 25, high], [long + 50, deep + 50, 20], Iron);
    // Its door has a pane and a handle.
    let door = [d + 70, deep - 140, low + 90, tall - 150];
    for (d, long) in [(door[0], 60), (door[0] + door[1] - 60, 60)] {
        add([a - 14, d, door[2]], [14, long, door[3]], Iron);
    }
    for z in [door[2], door[2] + door[3] - 60] {
        add([a - 14, door[0] + 60, z], [14, door[1] - 120, 60], Iron);
    }
    let pane = [6, door[1] - 120, door[3] - 120];
    add([a - 6, door[0] + 60, door[2] + 60], pane, Glass);
    add(
        [a - 40, door[0] + door[1] - 40, door[2] + 130],
        [26, 20, 110],
        Iron,
    );
    out
}

/// Its pipe: one up from the stove, and one on a lattice of its own, that lies
/// and goes into the chimney.
pub fn pipes(house: &House, front: &Wall) -> (Seat, Frame, Seat) {
    const WIDE: i16 = 130;
    let stack = stack(house)[0][0];
    let [a, d] = [stack - 380, middle(house)[1]];
    let (from, bend) = (LEVEL + 710, LEVEL + 1500);
    let up = front
        .seat(
            [a - WIDE / 2, d - WIDE / 2, from],
            [WIDE, WIDE, bend - from],
            Iron,
        )
        .form(PIPE)
        .paint(CLEAN);
    let on = Frame {
        at: [a + WIDE / 2 - 25, d, bend - WIDE / 2 - 20].map(|v| f32::from(v) * 1e-3),
        turn: about(1, std::f32::consts::FRAC_PI_2),
    };
    let long = stack - (a + WIDE / 2 - 25);
    let lies = Seat::new([-WIDE / 2, -WIDE / 2, 0], [WIDE, WIDE, long], Iron);
    (up, on.on(&front.frame()), lies.form(PIPE).paint(CLEAN))
}
