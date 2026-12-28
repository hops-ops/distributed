//! Small things that people put down, stand on a shelf or grow in a pot. Each is
//! on a lattice of its own, turned as it happened to be put there. Its front, and
//! the lattice's y, is where one looks at it from.
use super::{
    about,
    material::{BRASS, CHROME, CLEAN, DIAL, ENAMEL, LACQUER, LIT, STEEL, VESSEL},
    Form, Frame, Material, Plan, Seat,
};
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, TAU};
use Material::{Ceramic, Food, Glass, Glasswool, Iron, Leaf, Paper, Pine, Tin};

/// The middle of the foot of something on the first lattice (mm), and how far it
/// is turned (degrees).
pub type Spot = ([i16; 3], i16);

/// Glazes. What a pot is filled with is added to one, and [`VESSEL`].
pub const CREAM: u8 = 1;
pub const COBALT: u8 = 2;
pub const GREEN: u8 = 3;
pub const STONE: u8 = 4;
pub const CLAY: u8 = 5;
const TEA: u8 = 8;
const SOIL: u8 = 16;
/// Of pine: something carved and oiled, and a log. Both lie about.
pub const CARVED: u8 = 6;
pub const LOG: u8 = 7;
/// Of glass: that of a jar, of a bottle of wine and of one of oil.
const JAR: u8 = 2;
pub const WINE: u8 = 3;
pub const OIL: u8 = 4;
/// Of paper. A bag has none.
pub const BOOK: u8 = 1;
pub const NEWS: u8 = 2;
/// What is drawn on them hangs behind glass, or is of chalk.
pub const PRINT: u8 = 3;
pub const CHALK: u8 = 4;
/// A slip of paper that sticks to something.
pub const NOTE: u8 = 5;
/// From here on a carton in one of five colours.
pub const CARTON: u8 = 8;
/// Of food. Bread has none.
pub const APPLE: u8 = 1;
pub const ORANGE: u8 = 2;
pub const LEMON: u8 = 3;
pub const LEAVES: u8 = 4;
pub const PASTA: u8 = 5;
pub const FLOUR: u8 = 6;
pub const LENTILS: u8 = 7;
/// Of what grows. A stiff blade has none.
const HERB: u8 = 1;
const FLOWER: u8 = 2;

/// Of cloth: striped linen, a checked throw, a waxed coat, leather, and a mat.
pub const TOWEL: u8 = 4;
pub const PLAID: u8 = 5;
pub const WAXED: u8 = 6;
pub const LEATHER: u8 = 7;
pub const JUTE: u8 = 8;
pub const KILIM: u8 = 9;
pub const LINEN: u8 = 10;
pub const SACK: u8 = 11;
pub const QUILT: u8 = 12;
pub const CANVAS: u8 = 13;

type Profile = &'static [[f32; 2]];

/// How far below its rim something begins that stands in a pot (mm). One does not
/// see further into it.
const IN: i16 = 4;

fn lattice((at, turn): Spot) -> Frame {
    Frame {
        at: at.map(|v| 1e-3 * f32::from(v)),
        turn: about(2, f32::from(turn).to_radians()),
    }
}

/// The spot that is so far beside another one and before it, turned alike.
fn beside((mut at, turn): Spot, [x, y]: [i16; 2]) -> Spot {
    let (s, c) = f32::from(turn).to_radians().sin_cos();
    let [x, y] = [x, y].map(f32::from);
    at[0] += (x * c - y * s) as i16;
    at[1] += (x * s + y * c) as i16;
    (at, turn)
}

/// What stands at one spot.
pub struct Thing<'a> {
    plan: &'a mut Plan,
    on: Frame,
    frame: u16,
}

impl<'a> Thing<'a> {
    pub fn new(plan: &'a mut Plan, spot: Spot) -> Self {
        Self::on(plan, lattice(spot))
    }

    /// A part of it that leans, from here on: so far to one side of its middle, as
    /// it is turned about that, and up, and how far it leans out from there.
    pub fn leaning(&mut self, turn: f32, [out, up]: [i16; 2], lean: f32) -> Thing<'_> {
        let round = Frame {
            at: [0.; 3],
            turn: about(2, turn),
        };
        let on = Frame {
            at: [0., 1e-3 * f32::from(out), 1e-3 * f32::from(up)],
            turn: about(0, -lean),
        };
        Thing::on(self.plan, on.on(&round).on(&self.on))
    }

    fn on(plan: &'a mut Plan, on: Frame) -> Self {
        let frame = plan.lattice(on);
        Self { plan, on, frame }
    }

    pub fn block(
        &mut self,
        at: [i16; 3],
        size: [i16; 3],
        material: Material,
        paint: u8,
    ) -> &mut Seat {
        let seat = Seat::new(at, size, material).on(self.frame).paint(paint);
        self.plan.seats.push(seat);
        self.plan.seats.last_mut().expect("it was just laid")
    }

    /// Something turned, about its middle.
    pub fn round(
        &mut self,
        profile: Profile,
        wide: i16,
        [z, top]: [i16; 2],
        material: Material,
        paint: u8,
    ) -> &mut Seat {
        let at = [-wide / 2, -wide / 2, z];
        let seat = self.block(at, [wide, wide, top - z], material, paint);
        seat.form = Form::Round { profile, flutes: 0 };
        seat
    }

    /// A handle that goes around from one place on a side to another one, so high,
    /// and as thick as this.
    fn handle(&mut self, turn: f32, at: [i16; 2], high: i16, thick: i16, of: (Material, u8)) {
        let mut side = self.leaning(turn, at, FRAC_PI_2);
        bow(&mut side, [thick, high], of);
    }
}

/// Half a ring in the plane of y, from its open side on up.
pub fn bow(on: &mut Thing, [thick, high]: [i16; 2], (material, paint): (Material, u8)) {
    // On its lattice a ring goes around y.
    let mut on = on.leaning(FRAC_PI_2, [0, 0], 0.);
    let half = 1.35_f32;
    let inner = 1. - 2. * f32::from(thick) / f32::from(high);
    let deep = f32::from(high) * 0.5 * (1. - inner * half.cos());
    let at = [-high / 2, -thick / 2, 0];
    on.block(at, [high, thick, deep as i16], material, paint)
        .form = Form::Arc {
        half,
        inner,
        lean: 0.,
    };
}

pub fn mug(plan: &mut Plan, spot: Spot, glaze: u8, full: bool) {
    let mut on = Thing::new(plan, spot);
    let paint = glaze + VESSEL + if full { TEA } else { 0 };
    let profile: Profile = &[[0., 0.84], [0.05, 0.94], [0.2, 1.], [1., 1.]];
    on.round(profile, 84, [0, 96], Ceramic, paint);
    on.handle(-FRAC_PI_2, [41, 50], 62, 11, (Ceramic, glaze));
}

pub fn plate(plan: &mut Plan, spot: Spot, wide: i16, glaze: u8) {
    let profile: Profile = &[[0., 0.56], [0.25, 0.60], [0.8, 0.96], [1., 1.]];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, wide / 11], Ceramic, glaze + VESSEL);
}

/// Six of them, one in the other.
pub fn plates(plan: &mut Plan, spot: Spot, wide: i16, glaze: u8) {
    let profile: Profile = &[
        [0., 0.56],
        [0.06, 0.60],
        [0.24, 0.98],
        [0.28, 1.],
        [0.29, 0.93],
        [0.41, 1.],
        [0.42, 0.93],
        [0.55, 1.],
        [0.56, 0.93],
        [0.70, 1.],
        [0.71, 0.93],
        [0.85, 1.],
        [0.86, 0.93],
        [1., 1.],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, wide / 4], Ceramic, glaze + VESSEL);
}

pub fn bowl(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], glaze: u8) {
    let profile: Profile = &[
        [0., 0.44],
        [0.08, 0.46],
        [0.1, 0.52],
        [0.3, 0.74],
        [0.6, 0.92],
        [1., 1.],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, high], Ceramic, glaze + VESSEL);
}

/// A straight pot, for spoons or a bin.
pub fn pot(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], of: (Material, u8)) {
    let profile: Profile = &[[0., 0.90], [0.03, 0.94], [0.95, 0.98], [0.96, 1.], [1., 1.]];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, high], of.0, of.1 + VESSEL);
}

/// One fruit, or one that lies on others.
pub fn fruit(plan: &mut Plan, spot: Spot, what: u8) {
    static BALL: [[f32; 2]; 9] = [
        [0., 0.3],
        [0.06, 0.55],
        [0.2, 0.83],
        [0.4, 0.99],
        [0.58, 1.],
        [0.78, 0.86],
        [0.92, 0.60],
        [0.98, 0.36],
        [1., 0.12],
    ];
    let [wide, high] = [[78, 72], [82, 78], [62, 80]][usize::from(what - APPLE)];
    let mut on = Thing::new(plan, spot);
    on.round(&BALL, wide, [0, high], Food, what);
}

/// A bowl with some fruit in it. One sees only what looks out of it.
pub fn fruits(plan: &mut Plan, ([x, y, z], turn): Spot, glaze: u8) {
    bowl(plan, ([x, y, z], turn), [310, 110], glaze);
    let mut put = |far: f32, around: f32, up: i16, what| {
        let (s, c) = around.sin_cos();
        let (at, turn) = beside(([x, y, z], turn), [far * c, far * s].map(|v| v as i16));
        fruit(
            plan,
            ([at[0], at[1], z + up], turn + (around * 200.) as i16),
            what,
        );
    };
    for (i, what) in [ORANGE, APPLE, APPLE, LEMON, ORANGE, APPLE]
        .into_iter()
        .enumerate()
    {
        put(84., TAU / 6. * i as f32, 84 + (i % 2) as i16 * 5, what);
    }
    put(8., 0.4, 104, APPLE);
}

pub fn loaf(plan: &mut Plan, spot: Spot) {
    let profile: Profile = &[
        [0., 0.88],
        [0.1, 0.98],
        [0.35, 1.],
        [0.6, 0.93],
        [0.8, 0.76],
        [0.93, 0.48],
        [1., 0.12],
    ];
    let mut on = Thing::new(plan, spot);
    let seat = on.block([-140, -65, 0], [280, 130, 108], Food, 0);
    seat.form = Form::Round { profile, flutes: 0 };
}

/// A kettle for the stove.
pub fn kettle(plan: &mut Plan, spot: Spot, paint: u8) {
    let profile: Profile = &[
        [0., 0.94],
        [0.05, 1.],
        [0.35, 0.97],
        [0.62, 0.80],
        [0.74, 0.58],
        [0.75, 0.52],
        [0.82, 0.42],
        [0.85, 0.10],
        [0.87, 0.14],
        [0.95, 0.15],
        [1., 0.06],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, 210, [0, 180], Tin, paint);
    let spout: Profile = &[[0., 1.], [0.5, 0.66], [1., 0.56]];
    let mut lean = on.leaning(-FRAC_PI_2, [78, 62], 0.85);
    lean.round(spout, 46, [0, 125], Tin, paint);
    bow(
        &mut on.leaning(FRAC_PI_2, [0, 118], 0.),
        [13, 178],
        (Tin, paint),
    );
}

pub fn teapot(plan: &mut Plan, spot: Spot, glaze: u8) {
    let profile: Profile = &[
        [0., 0.56],
        [0.04, 0.60],
        [0.18, 0.88],
        [0.38, 1.],
        [0.56, 0.93],
        [0.70, 0.66],
        [0.71, 0.58],
        [0.80, 0.42],
        [0.85, 0.12],
        [0.88, 0.11],
        [0.95, 0.17],
        [1., 0.08],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, 165, [0, 150], Ceramic, glaze);
    let spout: Profile = &[[0., 1.], [0.45, 0.62], [1., 0.42]];
    let mut lean = on.leaning(-FRAC_PI_2, [66, 42], 0.80);
    lean.round(spout, 44, [0, 105], Ceramic, glaze);
    on.handle(FRAC_PI_2, [70, 66], 84, 12, (Ceramic, glaze));
}

/// A tin with a lid.
pub fn caddy(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], paint: u8) {
    let profile: Profile = &[
        [0., 0.98],
        [0.02, 1.],
        [0.78, 1.],
        [0.80, 0.94],
        [0.81, 0.97],
        [0.97, 0.97],
        [1., 0.90],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, high], Tin, paint);
}

/// A glass jar with something dry in it, and how full it is.
pub fn jar(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], full: f32, what: u8) {
    let profile: Profile = &[
        [0., 0.93],
        [0.04, 1.],
        [0.80, 1.],
        [0.92, 0.80],
        [0.95, 0.76],
        [1., 0.78],
    ];
    let mut on = Thing::new(plan, spot);
    let within: Profile = &[[0., 0.95], [0.06, 1.], [1., 1.]];
    let top = 6 + (full * f32::from(high) * 0.8) as i16;
    on.round(within, wide - 8, [5, top], Food, what);
    on.round(profile, wide, [0, high], Glass, JAR);
    let lid: Profile = &[[0., 1.], [0.45, 1.], [0.6, 0.35], [1., 0.45]];
    on.round(lid, wide * 4 / 5, [high, high + 38], Tin, BRASS);
}

pub fn bottle(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], paint: u8) {
    let profile: Profile = &[
        [0., 0.95],
        [0.02, 1.],
        [0.60, 1.],
        [0.68, 0.88],
        [0.76, 0.46],
        [0.80, 0.38],
        [0.95, 0.35],
        [0.955, 0.42],
        [1., 0.42],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, high], Glass, paint);
}

/// A pot with spoons, a whisk and a ladle in it.
pub fn spoons(plan: &mut Plan, spot: Spot, glaze: u8) {
    pot(plan, spot, [125, 150], (Ceramic, glaze));
    let mut on = Thing::new(plan, spot);
    let profile: Profile = &[
        [0., 0.22],
        [0.68, 0.26],
        [0.76, 0.62],
        [0.87, 1.],
        [0.96, 0.8],
        [1., 0.3],
    ];
    for (i, long) in [185, 150, 200, 165, 175].into_iter().enumerate() {
        let turn = TAU / 5. * i as f32 + 0.4;
        let mut lean = on.leaning(turn, [30, 150 - IN], 0.16 + 0.05 * (i % 3) as f32);
        let of = [(Pine, CARVED), (Tin, STEEL), (Pine, CARVED)][i % 3];
        lean.block([-25, -6, 0], [50, 12, long], of.0, of.1).form =
            Form::Round { profile, flutes: 0 };
    }
}

/// Books that lie on each other, the largest one below.
pub fn pile(plan: &mut Plan, ([x, y, mut z], turn): Spot, count: i16) {
    for i in 0..count {
        let thick = [32, 24, 38, 19, 28][(i % 5) as usize];
        let mut on = Thing::new(
            plan,
            ([x, y, z], turn + [0, 9, -6, 14, 3][(i % 5) as usize]),
        );
        let [long, deep] = [250 - 14 * i, 178 - 11 * i];
        on.block([-long / 2, -deep / 2, 0], [long, deep, thick], Paper, BOOK);
        z += thick;
    }
}

pub fn newspaper(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    on.block([-150, -200, 0], [300, 400, 9], Paper, NEWS);
}

/// Stiff blades that stand in a pot, each as it grew.
pub fn blades(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], glaze: u8) {
    pot(plan, spot, [wide, high], (Ceramic, glaze + SOIL));
    let mut on = Thing::new(plan, spot);
    for i in 0..11_i16 {
        let turn = 2.4 * f32::from(i);
        let out = wide / 30 * i;
        let tall = high * 12 / 5 - high / 9 * ((i * 5) % 11);
        let mut leaf = on.leaning(turn, [out, high - IN], 0.03 + 0.021 * f32::from(i));
        let broad = 46 + (i * 7) % 16;
        let at = [-broad / 2, -2, 0];
        leaf.block(at, [broad, 5, tall], Leaf, 0).form = Form::Point(0.5);
    }
}

/// Small leaves all around in a pot.
pub fn herb(plan: &mut Plan, spot: Spot, wide: i16, glaze: u8) {
    let high = wide * 9 / 10;
    pot(plan, spot, [wide, high], (Ceramic, glaze + SOIL));
    let mut on = Thing::new(plan, spot);
    for i in 0..28_i16 {
        // Those in the middle stand, the others hang over.
        let share = f32::from(i) / 28.;
        let mut leaf = on.leaning(
            2.4 * f32::from(i),
            [wide / 9, high - IN],
            0.1 + 1.25 * share,
        );
        let [broad, long] = [wide * 3 / 8, wide * (6 + (i * 5) % 7) / 10];
        let at = [-broad / 2, -1, 0];
        leaf.block(at, [broad, 3, long], Leaf, HERB).form = Form::Point(0.35);
    }
}

/// Tulips in a vase.
pub fn flowers(plan: &mut Plan, spot: Spot, glaze: u8) {
    let profile: Profile = &[
        [0., 0.62],
        [0.04, 0.66],
        [0.3, 0.98],
        [0.45, 1.],
        [0.7, 0.72],
        [0.88, 0.52],
        [1., 0.62],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, 130, [0, 200], Ceramic, glaze + VESSEL);
    let tulip: Profile = &[
        [0., 0.14],
        [0.79, 0.12],
        [0.80, 0.5],
        [0.84, 0.9],
        [0.9, 1.],
        [0.96, 0.86],
        [1., 0.55],
    ];
    for i in 0..9_i16 {
        let (turn, lean) = (2.4 * f32::from(i), 0.06 + 0.05 * f32::from(i));
        let mut stem = on.leaning(turn, [4 * (i % 3), 200 - IN], lean);
        let long = 250 - 12 * ((i * 4) % 9);
        stem.round(tulip, 48, [0, long], Leaf, FLOWER);
        if i % 2 == 0 {
            let mut leaf = on.leaning(turn + 0.7, [14, 200 - IN], lean + 0.25);
            leaf.block([-17, -1, 0], [34, 3, 190], Leaf, HERB).form = Form::Point(0.3);
        }
    }
}

/// Split logs in a pile, so many side by side below, and one less in each row on
/// them. Every other one lies on its bark.
pub fn logs(plan: &mut Plan, spot: Spot, count: i16) {
    const SIZE: [i16; 3] = [118, 380, 92];
    for row in 0..count / 2 {
        for i in 0..count - 2 * row {
            let off = (f32::from(i + row) - 0.5 * f32::from(count - 1)) * 68.;
            let (mut at, turn) = beside(spot, [off as i16, 0]);
            at[2] += SIZE[2] / 2 + row * SIZE[2];
            let rolled = Frame {
                at: [0., 0.013 * f32::from((i * 5 + row * 3) % 4), 0.],
                turn: about(1, f32::from(i % 2) * PI),
            };
            let mut on = Thing::on(plan, rolled.on(&lattice((at, turn))));
            on.block(SIZE.map(|v| -v / 2), SIZE, Pine, LOG).form = Form::Wedge(0.14);
        }
    }
}

/// A bin of brushed steel with a lid.
pub fn bin(plan: &mut Plan, spot: Spot) {
    let profile: Profile = &[
        [0., 0.97],
        [0.01, 1.],
        [0.86, 1.],
        [0.862, 0.97],
        [0.872, 0.97],
        [0.874, 1.],
        [0.93, 0.98],
        [0.97, 0.82],
        [1., 0.35],
    ];
    Thing::new(plan, spot).round(profile, 290, [0, 620], Tin, STEEL);
}

/// A coat on a hook, which is at its spot.
pub fn coat(plan: &mut Plan, spot: Spot, paint: u8) {
    let profile: Profile = &[
        [0., 1.],
        [0.35, 0.90],
        [0.72, 0.88],
        [0.86, 0.94],
        [0.93, 0.74],
        [0.97, 0.36],
        [1., 0.26],
    ];
    let sleeve: Profile = &[[0., 0.72], [0.6, 0.86], [0.93, 1.], [1., 0.5]];
    let mut on = Thing::new(plan, spot);
    let body = on.block([-200, -18, -900], [400, 140, 935], Glasswool, paint);
    body.form = Form::Round { profile, flutes: 0 };
    for side in [-1., 1.] {
        let mut arm = on.leaning(side * FRAC_PI_2, [225, -680], -0.10);
        arm.block([-55, -45, 0], [110, 90, 590], Glasswool, paint)
            .form = Form::Round {
            profile: sleeve,
            flutes: 0,
        };
    }
}

/// A pair of boots.
pub fn boots(plan: &mut Plan, spot: Spot) {
    let shoe: Profile = &[[0., 0.95], [0.18, 1.], [0.5, 0.92], [0.85, 0.7], [1., 0.5]];
    let shaft: Profile = &[[0., 0.86], [0.4, 0.80], [0.94, 0.98], [1., 1.]];
    for (off, more) in [(-62, -7), (62, 9)] {
        let (at, turn) = beside(spot, [off, 0]);
        let mut on = Thing::new(plan, (at, turn + more));
        let block = on.block([-50, -90, 0], [100, 285, 85], Glasswool, LEATHER);
        block.form = Form::Round {
            profile: shoe,
            flutes: 0,
        };
        on.block([-50, -85, 80], [100, 118, 175], Glasswool, LEATHER + VESSEL)
            .form = Form::Round {
            profile: shaft,
            flutes: 0,
        };
    }
}

/// A low table, or a stool with a round seat.
pub fn table(plan: &mut Plan, spot: Spot, [long, deep, tall]: [i16; 3], paint: u8) {
    const LEG: i16 = 42;
    let mut on = Thing::new(plan, spot);
    let (a, d) = (long / 2 - 30, deep / 2 - 30);
    for x in [-a, a - LEG] {
        for y in [-d, d - LEG] {
            on.block([x, y, 0], [LEG, LEG, tall - 28], Pine, paint);
        }
        let rail = [18, 2 * d - 2 * LEG, 60];
        on.block([x + 12, LEG - d, tall - 88], rail, Pine, paint);
    }
    for y in [-d + 12, d - 30] {
        let rail = [2 * a - 2 * LEG, 18, 60];
        on.block([LEG - a, y, tall - 88], rail, Pine, paint);
    }
    on.block(
        [-long / 2, -deep / 2, tall - 28],
        [long, deep, 28],
        Pine,
        paint,
    );
}

pub fn stool(plan: &mut Plan, spot: Spot, tall: i16, paint: u8) {
    let mut on = Thing::new(plan, spot);
    let seat: Profile = &[[0., 0.90], [0.3, 1.], [0.8, 1.], [1., 0.95]];
    on.round(seat, 340, [tall, tall + 34], Pine, paint);
    let leg: Profile = &[[0., 0.70], [0.5, 1.], [1., 0.70]];
    // How far its feet stand out under the ends of its legs.
    let out = tall / 7;
    for i in 0..4 {
        let turn = FRAC_PI_2 * (i as f32 + 0.5);
        let mut lean = on.leaning(turn, [110 + out, 0], -f32::from(out) / f32::from(tall));
        lean.round(leg, 36, [0, tall + 5], Pine, paint);
    }
    // Two pairs of rungs, one pair above the other. What came last is felt out, and
    // the ends of a rung find the leg.
    let mut on = Thing::new(plan, spot);
    for (x, up) in [(true, tall / 3), (false, tall / 3 + 40)] {
        // Where the legs are at that height.
        let far = (f32::from(110 + out - up / 7) * FRAC_1_SQRT_2) as i16;
        for side in [-far - 2, far - 20] {
            let (at, size) = ([side, 10 - far, up], [22, 2 * far - 20, 22]);
            let turned = |v: [i16; 3]| if x { v } else { [v[1], v[0], v[2]] };
            on.block(turned(at), turned(size), Pine, paint);
        }
    }
}

/// Something drawn, in its frame. The wall is at its spot, and its middle.
pub fn picture(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2], frame: u8, what: u8) {
    const EDGE: i16 = 28;
    let mut on = Thing::new(plan, spot);
    let [x, z] = [-wide / 2, -high / 2];
    for x in [x, -x - EDGE] {
        on.block([x, 0, z], [EDGE, 24, high], Pine, frame);
    }
    let within = [wide - 2 * EDGE, high - 2 * EDGE];
    for z in [z, -z - EDGE] {
        on.block([x + EDGE, 0, z], [within[0], 24, EDGE], Pine, frame);
    }
    // Its frame holds it, and it keeps off the wall.
    let at = [x + EDGE, 9, z + EDGE];
    on.block(at, [within[0], 9, within[1]], Paper, what);
}

/// A cup on its saucer.
pub fn cup(plan: &mut Plan, ([x, y, z], turn): Spot, glaze: u8, full: bool) {
    plate(plan, ([x, y, z], turn), 145, glaze);
    let profile: Profile = &[
        [0., 0.44],
        [0.08, 0.50],
        [0.35, 0.82],
        [0.7, 0.96],
        [1., 1.],
    ];
    let mut on = Thing::new(plan, ([x, y, z + 13], turn));
    let paint = glaze + VESSEL + if full { TEA } else { 0 };
    on.round(profile, 92, [0, 60], Ceramic, paint);
    on.handle(-FRAC_PI_2, [40, 34], 40, 8, (Ceramic, glaze));
}

/// A lamp for a table. Its bulb hangs out of its shade a little.
pub fn lamp(plan: &mut Plan, spot: Spot, glaze: u8) {
    let base: Profile = &[
        [0., 0.62],
        [0.05, 0.66],
        [0.3, 0.98],
        [0.42, 1.],
        [0.62, 0.72],
        [0.8, 0.30],
        [0.86, 0.20],
        [1., 0.20],
    ];
    let shade: Profile = &[[0., 1.], [1., 0.62]];
    let mut on = Thing::new(plan, spot);
    on.round(base, 170, [0, 270], Ceramic, glaze);
    on.round(
        &[[0., 0.4], [0.5, 1.], [1., 0.8]],
        74,
        [270, 330],
        Glass,
        LIT,
    );
    on.round(shade, 320, [330, 510], Pine, 1);
}

/// A bag of paper that stands, folded at its top.
pub fn bag(plan: &mut Plan, spot: Spot, [wide, deep, high]: [i16; 3]) {
    let mut on = Thing::new(plan, spot);
    on.block([-wide / 2, -deep / 2, 0], [wide, deep, high], Paper, 0);
    let top = [wide - 12, 16, 34];
    on.block([-top[0] / 2, -8, high], top, Paper, 0);
}

pub fn carton(plan: &mut Plan, spot: Spot, size: [i16; 3], paint: u8) {
    let at = [-size[0] / 2, -size[1] / 2, 0];
    Thing::new(plan, spot).block(at, size, Paper, CARTON + paint);
}

/// An open sack of tea, its rim rolled down.
pub fn sack(plan: &mut Plan, spot: Spot, [wide, high]: [i16; 2]) {
    let profile: Profile = &[
        [0., 0.80],
        [0.06, 0.93],
        [0.35, 1.],
        [0.7, 0.92],
        [0.86, 0.84],
        [0.87, 0.95],
        [0.95, 0.97],
        [1., 0.90],
    ];
    let mut on = Thing::new(plan, spot);
    on.round(profile, wide, [0, high], Glasswool, SACK + VESSEL);
}

/// Scales of a shop: two pans of brass over an iron body, and weights.
pub fn scales(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    on.block([-190, -70, 0], [380, 140, 34], Iron, CLEAN);
    on.block([-150, -34, 34], [300, 68, 62], Iron, CLEAN);
    let pan: Profile = &[[0., 0.30], [0.2, 0.36], [0.6, 0.86], [1., 1.]];
    for x in [-135, 135] {
        on.block([x - 11, -11, 96], [22, 22, 40], Iron, BRASS);
        let mut on = on.leaning(FRAC_PI_2, [-x, 136], 0.);
        on.round(pan, 215, [0, 34], Tin, BRASS + VESSEL);
    }
    let weight: Profile = &[
        [0., 1.],
        [0.7, 1.],
        [0.74, 0.4],
        [0.82, 0.4],
        [0.86, 0.62],
        [1., 0.5],
    ];
    for (x, wide) in [(-10, 52), (52, 42), (100, 32)] {
        let mut on = Thing::new(plan, beside(spot, [x, 130]));
        on.round(weight, wide, [0, wide * 4 / 3], Iron, BRASS);
    }
}

/// An old till of brass on its drawer, with rows of round keys.
pub fn till(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    on.block([-215, -200, 0], [430, 400, 105], Pine, 5);
    on.block([-24, 200, 40], [48, 16, 24], Iron, BRASS);
    on.block([-200, -185, 105], [400, 200, 270], Iron, BRASS);
    on.block([-175, -160, 375], [350, 120, 26], Iron, BRASS);
    // Behind glass at its top stands what was paid last.
    on.block([-150, -140, 401], [300, 60, 78], Iron, CLEAN);
    for x in [-92, -22, 48] {
        on.block([x, -146, 412], [44, 6, 54], Iron, ENAMEL);
    }
    // Steps, on which the keys stand.
    for row in 0..3 {
        let (y, high) = (15 + 55 * row, 190 - 55 * row);
        on.block([-200, y, 105], [400, 55, high], Iron, BRASS);
        for i in 0..6 {
            let mut key = on.leaning(0., [y + 28, 105 + high], 0.);
            let x = -150 + 60 * i;
            let seat = key.block([x - 15, -15, 0], [30, 30, 16], Iron, ENAMEL);
            seat.form = Form::Round {
                profile: &[[0., 0.5], [0.4, 0.5], [0.5, 1.], [1., 0.9]],
                flutes: 0,
            };
        }
    }
}

/// A bed, whose head is at its spot, with a cover that hangs over its sides.
pub fn bed(plan: &mut Plan, spot: Spot, cover: u8) {
    const WIDE: i16 = 960;
    const LONG: i16 = 2000;
    let mut on = Thing::new(plan, spot);
    for x in [-WIDE / 2, WIDE / 2 - 60] {
        for (y, tall) in [(0, 980), (LONG - 60, 560)] {
            on.block([x, y, 0], [60, 60, tall], Pine, 5);
        }
        on.block([x + 15, 60, 230], [30, LONG - 120, 130], Pine, 5);
    }
    for (y, up) in [(15, [330, 900]), (LONG - 45, [230, 500])] {
        let size = [WIDE - 120, 30, up[1] - up[0]];
        on.block([60 - WIDE / 2, y, up[0]], size, Pine, 5);
    }
    let within = [WIDE - 90, LONG - 120];
    on.block(
        [-within[0] / 2, 60, 345],
        [within[0], within[1], 15],
        Pine,
        0,
    );
    on.block(
        [-within[0] / 2, 60, 360],
        [within[0], within[1], 170],
        Glasswool,
        2,
    );
    on.block(
        [-WIDE / 2 - 25, 640, 530],
        [WIDE + 50, LONG - 720, 60],
        Glasswool,
        cover,
    );
    for x in [-WIDE / 2 - 25, WIDE / 2 + 1] {
        on.block([x, 640, 330], [24, LONG - 720, 200], Glasswool, cover);
    }
    // The sheet, turned back over it, and a pillow.
    on.block(
        [-WIDE / 2 - 20, 520, 530],
        [WIDE + 40, 118, 66],
        Glasswool,
        LINEN,
    );
    on.block([-320, 95, 530], [640, 400, 120], Glasswool, LINEN);
}

/// A small round table on one foot.
pub fn round_table(plan: &mut Plan, spot: Spot, [wide, tall]: [i16; 2]) {
    let mut on = Thing::new(plan, spot);
    let foot: Profile = &[
        [0., 1.],
        [0.02, 1.],
        [0.04, 0.88],
        [0.07, 0.25],
        [0.12, 0.13],
        [0.94, 0.13],
        [1., 0.4],
    ];
    on.round(foot, wide * 3 / 5, [0, tall - 30], Iron, CLEAN);
    on.round(
        &[[0., 0.98], [0.3, 1.], [1., 1.]],
        wide,
        [tall - 30, tall],
        Pine,
        5,
    );
}

/// Slips of paper on a door, around its spot.
pub fn notes(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    for ([x, z], [wide, high]) in [
        ([-95, 0], [76, 76]),
        ([20, -45], [105, 148]),
        ([-70, -120], [62, 90]),
    ] {
        on.block([x, 0, z], [wide, 3, high], Paper, NOTE);
    }
}

/// A clock on a wall, whose face is at its spot.
pub fn clock(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    let mut on = on.leaning(0., [0, 0], FRAC_PI_2);
    on.round(&[[0., 1.], [0.8, 1.], [1., 0.97]], 280, [0, 34], Iron, DIAL);
}

/// A knob on something upright, whose face is at its spot.
pub fn knob(plan: &mut Plan, spot: Spot, wide: i16, paint: u8) {
    let profile: Profile = &[
        [0., 1.],
        [0.08, 1.],
        [0.1, 0.42],
        [0.45, 0.38],
        [0.55, 0.72],
        [0.72, 0.96],
        [0.88, 0.86],
        [1., 0.45],
    ];
    let mut on = Thing::new(plan, spot);
    let mut on = on.leaning(0., [0, 0], FRAC_PI_2);
    on.round(profile, wide, [0, wide], Iron, paint);
}

/// Cloth in one colour, or striped, that hangs over a bar or an edge: how wide it
/// is, how far it hangs down behind and before that, and how deep that is.
pub fn hung(plan: &mut Plan, spot: Spot, wide: i16, down: [i16; 2], deep: i16, paint: u8) {
    const THICK: i16 = 8;
    let mut on = Thing::new(plan, spot);
    on.block(
        [-wide / 2, -deep / 2 - THICK, 0],
        [wide, deep + 2 * THICK, THICK],
        Glasswool,
        paint,
    );
    for (y, down) in [(-deep / 2 - THICK, down[0]), (deep / 2, down[1])] {
        on.block([-wide / 2, y, -down], [wide, THICK, down], Glasswool, paint);
    }
}

/// A step ladder of aluminium that stands open, with its treads before it.
pub fn ladder(plan: &mut Plan, spot: Spot, tall: i16) {
    const WIDE: i16 = 460;
    const RAIL: i16 = 24;
    const LEAN: f32 = 0.22;
    // How far a leg is from the middle at some height.
    let out = |z: i16| 45 + (f32::from(tall - z) * LEAN.tan()) as i16;
    let long = (f32::from(tall) / LEAN.cos()) as i16;
    let mut on = Thing::new(plan, spot);
    for (turn, deep) in [(0., 62), (PI, 36)] {
        let mut legs = on.leaning(turn, [out(0), 0], -LEAN);
        for x in [-WIDE / 2, WIDE / 2 - RAIL] {
            let at = [x, -deep / 2, deep / 9];
            legs.block(at, [RAIL, deep, long - deep / 9], Iron, STEEL);
        }
    }
    let mut on = Thing::new(plan, spot);
    let (x, within) = (RAIL - WIDE / 2, WIDE - 2 * RAIL);
    for z in (1..5).map(|i| i * tall / 5) {
        on.block([x, out(z) - 45, z], [within, 90, 24], Iron, STEEL);
    }
    for z in [tall / 4, tall * 2 / 3] {
        on.block([x, -out(z) - 10, z], [within, 20, 34], Iron, STEEL);
    }
    let cap = [WIDE + 20, 170, 34];
    on.block([-WIDE / 2 - 10, -85, tall - 6], cap, Iron, STEEL);
}

/// A bucket of joint compound, and the knife for it across its rim.
pub fn bucket(plan: &mut Plan, spot: Spot) {
    const HIGH: i16 = 330;
    let profile: Profile = &[[0., 0.86], [0.88, 0.97], [0.9, 1.], [1., 1.]];
    let mut on = Thing::new(plan, spot);
    on.round(profile, 290, [0, HIGH], Tin, VESSEL + LACQUER + 4);
    let mut bail = on.leaning(0., [0, HIGH - 24], 1.8);
    let mut bail = bail.leaning(FRAC_PI_2, [0, 0], 0.);
    bow(&mut bail, [6, 306], (Tin, CHROME));
    on.block([-150, -50, HIGH], [250, 100, 3], Tin, STEEL);
    on.block([100, -11, HIGH], [120, 22, 16], Tin, CLEAN);
}

/// A drill that stands on its battery.
pub fn drill(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    on.block([-36, -50, 0], [72, 112, 48], Iron, CLEAN);
    on.block([-17, -22, 48], [34, 44, 95], Iron, CLEAN);
    let mut on = on.leaning(0., [-75, 170], FRAC_PI_2);
    let barrel: Profile = &[[0., 0.8], [0.08, 1.], [0.75, 1.], [1., 0.75]];
    let chuck: Profile = &[[0., 1.], [0.6, 1.], [1., 0.5]];
    on.round(barrel, 58, [0, 150], Iron, LACQUER + 1);
    on.round(chuck, 42, [150, 196], Iron, CLEAN);
    on.round(&[[0., 1.], [1., 1.]], 8, [196, 270], Iron, STEEL);
}

/// A hammer that lies there.
pub fn hammer(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    on.block([-150, -14, 0], [290, 28, 20], Pine, CARVED);
    on.block([140, -45, 0], [28, 115, 26], Tin, STEEL);
}
