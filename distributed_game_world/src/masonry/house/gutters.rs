//! What catches the rain at the eaves: gutters of bent sheet metal, and pipes that bring it
//! down to the grass.
use super::{carpentry::parts, *};
use crate::masonry::{facing, material::COATED};
use Material::Tin;

/// How far a gutter comes out, and how high it is.
const WIDE: i16 = 120;
const TALL: i16 = 88;
/// Its back is on the boards at the ends of the rafters, and its edge below the shingles.
const BACK: i16 = ell::OUT + 20;
const FOOT: i16 = row(22);
/// What closes an end of it, and how far out it is as deep as in the back.
const CAP: i16 = 4;
const FLAT: i16 = 76;
/// A pipe, along the wall and away from it.
const PIPE: [i16; 2] = [76, 52];
/// How far it is from the corner, clear of the posts of a fence.
const ASIDE: i16 = 102;
/// So far it goes straight down from the gutter, and so far back to the wall.
const DROP: i16 = 70;
const FALL: i16 = 230;
/// Where it turns away from the wall, and how far it goes out and down there.
const TURN: i16 = GROUND + 230;
const KICK: [i16; 2] = [150, 120];
/// Parts of a pipe go so far into each other, and those at an angle are this much wider on
/// each side.
const LAP: i16 = 14;
const LOOSE: i16 = 3;

/// At places away from the wall, from where to where it reaches up.
static TROUGH: [[f32; 3]; 13] = [
    [0., 0., 1.],
    [0.034, 0., 1.],
    [0.034, 0., 0.046],
    [0.62, 0., 0.046],
    [0.62, 0., 0.20],
    [0.655, 0., 0.23],
    [0.655, 0.16, 0.23],
    [0.75, 0.22, 0.30],
    [0.84, 0.34, 0.44],
    [0.90, 0.48, 0.62],
    [0.94, 0.66, 0.84],
    [0.965, 0.78, 1.],
    [1., 0.82, 1.],
];
/// At places along the wall, from where to where it reaches out. Where it touches the wall it
/// is open.
static CHANNEL: [[f32; 3]; 15] = [
    [0., 0., 1.],
    [0.053, 0., 1.],
    [0.053, 0.92, 1.],
    [0.20, 0.92, 1.],
    [0.25, 0.85, 0.93],
    [0.30, 0.92, 1.],
    [0.45, 0.92, 1.],
    [0.50, 0.85, 0.93],
    [0.55, 0.92, 1.],
    [0.70, 0.92, 1.],
    [0.75, 0.85, 0.93],
    [0.80, 0.92, 1.],
    [0.947, 0.92, 1.],
    [0.947, 0., 1.],
    [1., 0., 1.],
];

/// A sheet with one section all along x. It tears across.
fn bent(at: [i16; 3], size: [i16; 3], section: &'static [[f32; 3]]) -> Seat {
    let along = (size[0] / 100).max(1) as u8;
    Seat::of(at, size, [along, 1, 1], Tin)
        .form(Form::Rolled(section))
        .paint(COATED[0])
}

/// From where to where there is one along the eaves of a wall: not where the roof of a porch
/// is, and beside another house up to the gutter of that.
fn runs(house: &House, wall: &Wall) -> Vec<[i16; 2]> {
    const LEAST: i16 = 300;
    let all = house.beside(wall, house.span(wall, -RAKE, BACK + WIDE), BACK);
    let porch = (house.porch && house.lift() == 0 && !house.joins && wall.turn == 0).then(|| {
        let [from, to] = house.door().along;
        [from - porch::BESIDE, to + porch::BESIDE]
    });
    let all = all.into_iter().flat_map(|[from, to]| match porch {
        Some([a, b]) => vec![[from, to.min(a)], [from.max(b), to]],
        None => vec![[from, to]],
    });
    all.filter(|[from, to]| to - from > LEAST).collect()
}

/// Hang one along the eaves of a wall, with a pipe beside each corner of the house that it
/// reaches. The house stands on one of the lattices.
pub fn hang(plan: &mut Plan, house: &House, wall: &Wall, on: u16) {
    let base = wall.frame().on(&plan.frames[usize::from(on)]);
    let mut lay = |at: [i16; 3], turn: [f32; 4], seats: Vec<Seat>| {
        let at = at.map(|v| 1e-3 * f32::from(v));
        let number = plan.lattice(Frame { at, turn }.on(&base));
        plan.seats.extend(seats.into_iter().map(|s| s.on(number)));
    };
    let runs = runs(house, wall);
    let gutters = runs.iter().flat_map(|&[from, to]| {
        let all = [from + CAP, to - CAP];
        parts(all, carpentry::stock(all))
            .map(|[a, long]| bent([a, 0, 0], [long, TALL, WIDE], &TROUGH).paint(COATED[1]))
    });
    let over = about(0, std::f32::consts::FRAC_PI_2);
    lay([0, -BACK, FOOT], over, gutters.collect());
    // On their lattice x goes away from the wall, and z down.
    let caps = runs.iter().flatten().enumerate().flat_map(|(i, &end)| {
        let a = if i % 2 == 0 { end } else { end - CAP };
        let part = |out: i16, wide| {
            Seat::of([out, -a - CAP, 0], [wide, CAP, TALL], [1; 3], Tin).paint(COATED[0])
        };
        [
            part(0, FLAT),
            part(FLAT, WIDE - FLAT).form(Form::Slope([1., 0.2])),
        ]
    });
    let down = facing([-1., 0., 0.], [0., 0., -1.]);
    lay([0, -BACK, FOOT + TALL], down, caps.collect());

    // The middle of a pipe at the wall, and of the hole in the gutter.
    let [near, far] = [house.face(wall) - PIPE[1] / 2, -BACK - WIDE / 2];
    let (low, high) = (TURN - wall.up, FOOT - DROP);
    let knee = high - FALL;
    let ground = Wall { up: 0, ..*wall };
    let mut slabs = Vec::new();
    for &[from, to] in &runs {
        let free = [
            (from == -RAKE).then_some((0, 1)),
            (to == wall.long + RAKE).then_some((wall.long, -1)),
        ];
        for (corner, way) in free.into_iter().flatten() {
            let place =
                |aside: i16, wide: i16| corner + way * aside - if way < 0 { wide } else { 0 };
            let a = place(ASIDE, PIPE[0]);
            // From a lower place to a higher one, each how far in and how high.
            let mut pipe = |[d, z]: [i16; 2], [to, top]: [i16; 2], more: i16| {
                let [x, y] = [to - d, top - z].map(f32::from);
                let long = x.hypot(y);
                let out = facing([0., -y / long, x / long], [1., 0., 0.]);
                let long = long as i16;
                let pieces = parts([-LAP, long + LAP], long / STOCK + 1).map(|[at, long]| {
                    let size = [long, PIPE[1] + 2 * more, PIPE[0] + 2 * more];
                    bent([at, -size[1] / 2, -more], size, &CHANNEL)
                });
                lay([a, d, z], out, pieces.collect());
            };
            pipe([far, high], [far, FOOT - LAP], 0);
            pipe([near, knee], [far, high], LOOSE);
            pipe([near, low], [near, knee], 0);
            pipe([near - KICK[0], low - KICK[1]], [near, low], LOOSE);
            // The water runs over a slab of concrete, or it would dig a hole.
            let at = [place(ASIDE - 44, 200), near - KICK[0] - 230, 0];
            slabs.push(ground.seat(at, [200, 360, GROUND + 40], Concrete).on(on));
        }
    }
    plan.seats.extend(slabs);
}
