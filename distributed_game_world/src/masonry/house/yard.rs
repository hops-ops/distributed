//! What is in front of the steps: a fence of pickets around a small yard, its
//! gate open, and slabs from there to the door.
use super::*;
use crate::masonry::Form;
use Material::Iron;

/// The fence stands this far from the edge of the lot, and ends as far from the
/// house. It is open here, in front of the door.
const LINE: i16 = 60;
const GATE: [i16; 2] = [2900, 4100];
/// Undersides of its two rails.
const RAILS: [i16; 2] = [GROUND + 170, GROUND + 640];
/// Voxels of a picket: the last one is its point.
const PICKET: [i16; 3] = [70, 19, 13 * 70];
const POINT: Form = Form::Point(12. / 13.);
/// From the middle of one to that of the next.
const APART: i16 = 126;
/// The middle of rails and posts, behind the faces of the pickets.
const MIDDLE: i16 = PICKET[1] + TWO / 2;

/// Hedges to both sides of the steps hide the concrete, and end below the
/// windows.
pub const HEDGES: [[[f32; 2]; 2]; 2] = [[[0.45, 3.1], [1.9, 3.1]], [[5.1, 3.1], [8.2, 3.1]]];

/// The house itself, its steps, and the slabs up to them (m).
pub const COVERS: [[[f32; 2]; 2]; 3] = [
    [[0., 3.53], SIZE],
    [[2.2, 2.43], [4.7, 3.53]],
    [[2.7, 0.], [4.2, 2.43]],
];

/// One on the level of the footings, with a cap of two boards.
fn post(wall: &Wall, a: i16, wide: i16) -> [Seat; 3] {
    let top = GROUND + 780 + 2 * wide;
    [(0, 0, top), (15, top, 22), (-15, top + 22, 22)].map(|(over, z, tall)| {
        let size = wide + 2 * over;
        let at = [a - over, MIDDLE - size / 2, z];
        wall.seat(at, [size, size, tall], Pine).paint(WHITE)
    })
}

/// Pickets on two rails, on the lattice of their side.
fn panel([from, to]: [i16; 2]) -> impl Iterator<Item = Seat> {
    let rail = move |z| Seat::new([from, PICKET[1], z], [to - from, TWO, FOUR], Pine);
    let count = (to - from + APART / 2) / APART;
    let pickets = carpentry::parts([from, to], count).map(|[a, long]| {
        let at = [a + (long - PICKET[0]) / 2, 0, GROUND + 50];
        Seat::of(at, PICKET, [1, 1, 13], Pine).form(POINT)
    });
    let all = RAILS.into_iter().map(rail).chain(pickets);
    all.map(|seat| seat.paint(WHITE))
}

/// The fence from one corner of the house to the other: its posts, and what is
/// nailed to them on lattices of its own.
pub fn fence(front: &Wall) -> (Vec<Seat>, Vec<(Frame, Vec<Seat>)>) {
    let wide = front.long + 2 * front.corner[0];
    let deep = front.corner[1] - THIN - TRIM - 2 * LINE;
    let line = &Wall::new([0, LINE], 0, wide, FOUR);
    let right = &Wall::new([wide, LINE], 1, deep, FOUR);
    let left = &Wall::new([0, LINE + deep], 3, deep, FOUR);
    let mut posts = Vec::new();
    for (wall, a, wide) in [
        (line, 0, FOUR),
        (line, wide - FOUR, FOUR),
        (line, GATE[0] - SIX, SIX),
        (line, GATE[1], SIX),
        (right, deep - FOUR, FOUR),
        (left, 0, FOUR),
    ] {
        posts.extend(post(wall, a, wide));
    }
    // Between two of those there is one more. The sides begin behind the corner.
    let corner = MIDDLE + FOUR / 2 + 1;
    let mut side = |wall: &Wall, spans: &[[i16; 2]]| {
        let mut panels = Vec::new();
        for &[from, to] in spans {
            let middle = (from + to - FOUR) / 2;
            posts.extend(post(wall, middle, FOUR));
            panels.extend(panel([from, middle]).chain(panel([middle + FOUR, to])));
        }
        (wall.frame(), panels)
    };
    let mut out = vec![
        side(line, &[[FOUR, GATE[0] - SIX], [GATE[1] + SIX, wide - FOUR]]),
        side(right, &[[corner, deep - FOUR]]),
        side(left, &[[FOUR, deep - corner]]),
    ];
    // The gate hangs behind its post on two straps, and is not quite open.
    const STRAP: i16 = 16;
    let straps = RAILS.map(|z| {
        let size = [STRAP, TWO, 60];
        Seat::new([-STRAP, PICKET[1], z + 15], size, Iron).paint(CLEAN)
    });
    let hinge = [GATE[0] - 10, LINE + MIDDLE + SIX / 2 + STRAP - 2];
    let open = Frame {
        turn: about(2, 1.45),
        ..Wall::new(hinge, 0, 0, FOUR).frame()
    };
    let gate = panel([0, GATE[1] - GATE[0] - 20]).chain(straps);
    out.push((open, gate.collect()));
    (posts, out)
}

/// Slabs up to the steps. The first ones hold the posts of the gate, which pulls
/// at them.
pub fn path(front: &Wall) -> Vec<Seat> {
    let area = [[GATE[0], 0], [GATE[1], front.corner[1] - porch::REACH]];
    let slabs = cladding::sheets(area, [(GATE[1] - GATE[0]) / 2, 430], 0, &[]);
    let flat = |[lo, hi]: Sheet| {
        let size = [hi[0] - lo[0], hi[1] - lo[1] - 8, GROUND + 15];
        Seat::new([lo[0], lo[1], 0], size, Concrete)
    };
    slabs.into_iter().map(flat).collect()
}
