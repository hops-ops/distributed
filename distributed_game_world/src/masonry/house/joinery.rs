//! Windows, doors, and the boards that hide where one thing meets another.
use super::*;

/// The lining of an opening.
const JAMB: i16 = 19;
/// Trim beside an opening is as wide as a two by four, and leaves a little of
/// the lining free.
const WIDE: i16 = FOUR;
const FREE: i16 = JAMB - 6;
/// How far that reaches beyond the opening.
pub const BESIDE: i16 = WIDE - FREE;
/// What is left above an opening for its trim.
pub const ABOVE: i16 = 95;
pub const SILL: i16 = 40;

/// Trim on one side of a wall: at which depth, how thick, from which height,
/// and how high it is above the opening.
struct Side {
    d: i16,
    thick: i16,
    low: i16,
    head: Option<i16>,
}

/// A lining from one face of the wall to the other, and trim on them.
fn cased(wall: &Wall, o: &Opening, low: i16, [near, far]: [i16; 2], sides: &[Side]) -> Vec<Seat> {
    let ([a, b], high) = (o.along, o.up[1] - JAMB);
    let board = |at, size| wall.seat(at, size, Pine).paint(WHITE);
    let deep = far - near;
    let mut out = vec![
        board([a, near, low], [JAMB, deep, o.up[1] - low]),
        board([b - JAMB, near, low], [JAMB, deep, o.up[1] - low]),
        board([a + JAMB, near, high], [b - a - 2 * JAMB, deep, JAMB]),
    ];
    for side in sides {
        for a in [a - BESIDE, b - FREE] {
            out.push(board(
                [a, side.d, side.low],
                [WIDE, side.thick, high - side.low],
            ));
        }
        if let Some(head) = side.head {
            let long = b - a + 2 * BESIDE;
            out.push(board([a - BESIDE, side.d, high], [long, side.thick, head]));
        }
    }
    out
}

/// A window with two sashes, or with one if it is small. Below the eaves the
/// frieze goes over it.
pub fn window(house: &House, wall: &Wall, o: &Opening, lights: [i16; 2]) -> Vec<Seat> {
    let ([a, b], [low, high]) = (o.along, o.up);
    let small = high - low < 1000;
    let lined = low < TOP;
    let deep = if lined { SIX + THIN } else { FOUR };
    let (foot, clear) = (low + SILL, house.clear(wall));
    let board = |at, size| wall.seat(at, size, Pine).paint(WHITE);
    let brick = house.is_brick(wall) && lined;
    let mut sides = vec![Side {
        d: -THIN - TRIM,
        thick: TRIM,
        low: foot + clear,
        head: above(house, wall),
    }];
    if lined {
        sides.push(Side {
            d: deep,
            thick: CASING,
            low: foot + clear,
            head: Some(WIDE),
        });
    }
    let mut out = cased(wall, o, foot, [-THIN, deep], &sides);
    // The sill, with a nose outside. Within there is a shelf on a board.
    let long = b - a + 2 * BESIDE;
    out.push(board([a, -THIN, low], [b - a, deep + THIN, SILL]));
    // Between bricks it is not wider than what is above it.
    let (nose, beside) = if brick {
        (-THIN - brick::FACE - 2, 0)
    } else {
        (62, 20)
    };
    out.push(board(
        [a - BESIDE - beside, -THIN - nose, low],
        [long + 2 * beside, nose, SILL],
    ));
    if lined {
        let shelf = foot - 25;
        out.push(board([a - BESIDE - 20, deep, shelf], [long + 40, 60, 25]));
        out.push(board(
            [a - BESIDE, deep, shelf - WIDE],
            [long, CASING, WIDE],
        ));
    }
    let within = [a + JAMB, b - JAMB];
    let (from, to) = (foot, high - JAMB);
    // They slide past each other, and their rails meet in the middle.
    let middle = (from + to) / 2;
    if small {
        out.extend(sash(wall, within, [from, to], 30, lights));
    } else {
        out.extend(sash(wall, within, [middle - 20, to], 30, lights));
        out.extend(sash(wall, within, [from, middle + 20], 30 + THICK, lights));
    }
    out
}

/// How high the trim above an opening is, where no frieze takes its place.
fn above(house: &House, wall: &Wall) -> Option<i16> {
    let frieze = house.is_top(wall) && !wall.is_side();
    let high = if house.is_brick(wall) {
        brick::OVER - HEAD
    } else {
        ABOVE
    };
    (!frieze).then_some(high + JAMB)
}

/// A pair of shutters that nobody closes any more, nailed to the siding or to bricks.
pub fn shutters(house: &House, wall: &Wall, o: &Opening) -> Vec<Seat> {
    const LEAF: [i16; 2] = [380, 28];
    const RAIL: i16 = 60;
    let ([a, b], [low, high]) = (o.along, [o.up[0], o.up[1] - JAMB - 4]);
    let out_at = if house.is_brick(wall) {
        house.face(wall)
    } else {
        -THIN - 36
    };
    let mut out = Vec::new();
    for a in [a - BESIDE - 25 - LEAF[0], b + BESIDE + 25] {
        let mut board = |[p, q]: [i16; 2], [low, high]: [i16; 2], thick: i16| {
            let at = [a + p, out_at - thick, low];
            let size = [q - p, thick, high - low];
            out.push(wall.seat(at, size, Pine).paint(house.accent));
        };
        for p in [0, LEAF[0] - RAIL] {
            board([p, p + RAIL], [low, high], LEAF[1]);
        }
        let within = [RAIL, LEAF[0] - RAIL];
        let middle = (low + high - RAIL) / 2;
        for z in [low, middle, high - RAIL] {
            board(within, [z, z + RAIL], LEAF[1]);
        }
        for up in [[low + RAIL, middle], [middle + RAIL, high - RAIL]] {
            board(within, up, LEAF[1] / 2);
        }
    }
    out
}

/// A blind of slats on two tapes, let down over half of a window.
pub fn blind(wall: &Wall, o: &Opening) -> Vec<Seat> {
    const COUNT: i16 = 13;
    const STEP: i16 = 50;
    const HEAD: i16 = 40;
    // Behind the sashes, and clear of the lining.
    let d = 30 + 2 * THICK + 8;
    let [a, b] = [o.along[0] + JAMB + 2, o.along[1] - JAMB - 2];
    let top = o.up[1] - JAMB - HEAD;
    let board = |at, size| wall.seat(at, size, Pine).paint(WHITE);
    let mut out = vec![board([a, d, top], [b - a, 36, HEAD])];
    let foot = top - COUNT * STEP;
    for a in [a + 150, b - 180] {
        out.push(board([a, d, foot], [40, 18, top - foot]));
    }
    let slats = (0..COUNT).map(|i| foot + i * STEP);
    out.extend(slats.map(|z| board([a, d + 18, z], [b - a, 4, STEP - 2])));
    out
}

/// Curtains of wool down to the floor, on a pole in front of the trim.
pub fn curtains(wall: &Wall, o: &Opening, paint: u8) -> Vec<Seat> {
    const FOLD: [i16; 2] = [74, 30];
    const FOLDS: i16 = 4;
    const POLE: i16 = 26;
    let ([a, b], face) = (o.along, SIX + THIN);
    let (d, top) = (face + 64, o.up[1] - JAMB + WIDE + 30);
    let ends = [a - BESIDE - 200, b + BESIDE + 200];
    let pole = [ends[1] - ends[0], POLE, POLE];
    let mut out = vec![wall.seat([ends[0], d + 10, top], pole, Pine).paint(WHITE)];
    for a in [ends[0], ends[1] - 14] {
        let bracket = wall.seat([a, face, top - 44], [14, d + 10 - face, 70], Material::Iron);
        out.push(bracket.paint(CLEAN));
    }
    for a in [ends[0] + 20, ends[1] - 20 - FOLDS * FOLD[0]] {
        out.extend((0..FOLDS).map(|i| {
            let at = [a + i * FOLD[0], d + i % 2 * 14, LEVEL];
            let size = [FOLD[0], FOLD[1], top - LEVEL];
            wall.seat(at, size, Material::Glasswool).paint(paint)
        }));
    }
    out
}

/// Slats high up in a gable, that let the air of the attic out.
pub fn vent(house: &House, wall: &Wall) -> Vec<Seat> {
    const SIZE: [i16; 2] = [360, 360];
    const SLAT: i16 = 40;
    let (middle, low, d) = (wall.long / 2, row(house.rows() - 6), -THIN - 36);
    let [a, b] = [middle - SIZE[0] / 2, middle + SIZE[0] / 2];
    let board = |[a, b]: [i16; 2], [z, top]: [i16; 2], thick: i16| {
        wall.seat([a, d - thick, z], [b - a, thick, top - z], Pine)
            .paint(WHITE)
    };
    let (within, high) = ([a + SLAT, b - SLAT], low + SIZE[1]);
    let mut out = vec![
        board([a, a + SLAT], [low, high], 30),
        board([b - SLAT, b], [low, high], 30),
        board(within, [low, low + SLAT], 30),
        board(within, [high - SLAT, high], 30),
    ];
    out.extend(
        carpentry::parts([low + SLAT, high - SLAT], 5)
            .map(|[z, tall]| board(within, [z + 14, z + tall], 18)),
    );
    out
}

/// Of a sash: how thick it is, how wide its frame and the bars between its
/// panes are, and how thick these are.
const THICK: i16 = 35;
const FRAME: i16 = 45;
const BAR: i16 = 20;
const PANE: i16 = 4;

pub fn sash(
    wall: &Wall,
    [a, b]: [i16; 2],
    [low, high]: [i16; 2],
    d: i16,
    lights: [i16; 2],
) -> Vec<Seat> {
    let board = |[a, b]: [i16; 2], [low, high]: [i16; 2]| {
        wall.seat([a, d, low], [b - a, THICK, high - low], Pine)
            .paint(WHITE)
    };
    let mut out = vec![
        board([a, a + FRAME], [low, high]),
        board([b - FRAME, b], [low, high]),
    ];
    let across = panes([a + FRAME, b - FRAME], lights[0]);
    let up = panes([low + FRAME, high - FRAME], lights[1]);
    out.push(board([a + FRAME, b - FRAME], [low, low + FRAME]));
    out.push(board([a + FRAME, b - FRAME], [high - FRAME, high]));
    for w in across.windows(2) {
        out.push(board([w[0][1], w[1][0]], [low + FRAME, high - FRAME]));
    }
    for &[a, b] in &across {
        for w in up.windows(2) {
            out.push(board([a, b], [w[0][1], w[1][0]]));
        }
        for &[low, high] in &up {
            let at = [a, d + (THICK - PANE) / 2, low];
            out.push(wall.seat(at, [b - a, PANE, high - low], Material::Glass));
        }
    }
    out
}

/// Where the panes are, with bars between them.
fn panes([from, to]: [i16; 2], count: i16) -> Vec<[i16; 2]> {
    carpentry::parts([from, to + BAR], count)
        .map(|[a, long]| [a, a + long - BAR])
        .collect()
}

/// The front door. It stands open.
pub fn door(house: &House, wall: &Wall, o: &Opening) -> Vec<Seat> {
    let ([a, b], deep, clear) = (o.along, SIX + THIN, house.clear(wall));
    let board = |at, size| wall.seat(at, size, Pine).paint(WHITE);
    let mut out = cased(
        wall,
        o,
        DECK,
        [-THIN, deep],
        &[
            Side {
                d: -THIN - TRIM,
                thick: TRIM,
                low: DECK + clear,
                head: above(house, wall),
            },
            Side {
                d: deep,
                thick: CASING,
                low: LEVEL + clear,
                head: Some(WIDE),
            },
        ],
    );
    // What one steps on, and a board below that.
    let sill = [b - a - 2 * JAMB, deep + THIN, LEVEL - DECK + 3];
    out.push(wall.seat([a + JAMB, -THIN, DECK], sill, Pine).paint(STAIN));
    if !house.is_brick(wall) {
        let kick = [b - a + 2 * BESIDE, TRIM, DECK - row(2)];
        out.push(board([a - BESIDE, -THIN - TRIM, row(2)], kick));
    }
    // The door itself is hung on the trim, a quarter turn open.
    let hinge = deep + CASING;
    let leaf = |[p, q]: [i16; 2], [low, high]: [i16; 2], thick: i16, material| {
        let at = [a + JAMB - 22 - thick / 2, hinge + p, LEVEL + 6 + low];
        let seat = wall.seat(at, [thick, q - p, high - low], material);
        seat.paint(if material == Pine { house.accent } else { 0 })
    };
    let (wide, tall, thick, stile) = (b - a - 2 * JAMB - 6, HEAD - JAMB - LEVEL - 10, 44, 115);
    let within = [stile, wide - stile];
    out.push(leaf([0, stile], [0, tall], thick, Pine));
    out.push(leaf([wide - stile, wide], [0, tall], thick, Pine));
    let rails = [[0, 220], [880, 1040], [1400, 1500], [tall - stile, tall]];
    for rail in rails {
        out.push(leaf(within, rail, thick, Pine));
    }
    let middle = [wide / 2 - 45, wide / 2 + 45];
    for (i, w) in rails.windows(2).enumerate() {
        let up = [w[0][1], w[1][0]];
        out.push(leaf(middle, up, thick, Pine));
        for side in [[within[0], middle[0]], [middle[1], within[1]]] {
            // Glass at the top.
            let (thick, material) = [(14, Pine), (14, Pine), (PANE, Material::Glass)][i];
            out.push(leaf(side, up, thick, material));
        }
    }
    out
}

/// A way through the inner wall, without a door.
pub fn doorway(wall: &Wall, o: &Opening) -> Vec<Seat> {
    let faces = [-THIN, wall.deep + THIN];
    let side = |d| Side {
        d,
        thick: CASING,
        low: LEVEL,
        head: Some(WIDE),
    };
    let sides = [side(faces[0] - CASING), side(faces[1])];
    let mut out = cased(wall, o, DECK, faces, &sides);
    let [a, b] = o.along;
    let sill = [b - a - 2 * JAMB, faces[1] - faces[0], LEVEL - DECK];
    out.push(
        wall.seat([a + JAMB, faces[0], DECK], sill, Pine)
            .paint(FLOOR),
    );
    out
}
