//! What is still done for the god: a fire beside her in one of two tripods, a
//! table before her with what people brought, and the doors, of which one has
//! fallen.
use super::{Site, DOOR, FLOOR, GATE, LONG, WALL};
use crate::masonry::{
    about,
    furniture::leaf,
    goods::{self, APPLE, ATTIC, CLAY, LEMON},
    material::BRONZE,
    Form, Frame, Material, Plan, Seat, BURNING,
};
use std::f32::consts::{FRAC_PI_2, TAU};
use Material::{Iron, Marble};

const MIDDLE: i16 = LONG[0] / 2;

pub fn all(site: &mut Site) {
    table(site);
    doors(site);
    let plan = &mut site.plan;
    let lit = plan.spot(0, [MIDDLE - 1430, 7560, FLOOR], 0.2);
    tripod(plan, lit);
    for (z, turn, rows) in [(0, 0.3, &[3][..]), (72, 1.7, &[2])] {
        let log = plan.spot(lit, [0, 0, HIGH + z], turn);
        plan.logs(log, [290, 74], rows, BURNING);
    }
    let cold = plan.spot(0, [MIDDLE + 1590, 8060, FLOOR], 0.7);
    tripod(plan, cold);
    for ([x, y], turn, size, glaze) in [
        ([-2230, 8960], 20, [470, 860], ATTIC),
        ([-2300, 8330], -35, [330, 560], CLAY),
        ([2260, 8980], 75, [440, 760], CLAY),
        ([2330, 8420], 10, [350, 620], ATTIC),
    ] {
        goods::amphora(plan, ([MIDDLE + x, y, FLOOR], turn), size, glaze);
    }
}

/// A slab on two upright ones.
fn table(site: &mut Site) {
    const Y: i16 = 7140;
    const TALL: i16 = 760;
    for x in [MIDDLE - 540, MIDDLE + 540] {
        for (wide, deep, [low, high]) in [(190, 500, [0, 90]), (120, 430, [90, TALL - 80])] {
            let [a, b] = [wide / 2, deep / 2];
            let ends = [[x - a, Y - b, FLOOR + low], [x + a, Y + b, FLOOR + high]];
            site.block(ends, Marble);
        }
    }
    let top = [
        [MIDDLE - 760, Y - 280, FLOOR + TALL - 80],
        [MIDDLE + 760, Y + 280, FLOOR + TALL],
    ];
    site.block(top, Marble);
    let plan = &mut site.plan;
    let at = |x, y| [MIDDLE + x, Y + y, FLOOR + TALL];
    goods::fruits(plan, (at(-90, 30), 15), CLAY);
    goods::loaf(plan, (at(-440, -60), 25));
    goods::loaf(plan, (at(-560, 130), -12));
    goods::amphora(plan, (at(510, 60), 40), [210, 340], ATTIC);
    goods::bowl(plan, (at(260, -90), 0), [230, 80], ATTIC);
    goods::fruit(plan, (at(130, -190), 0), APPLE);
    goods::fruit(plan, (at(370, 170), 0), LEMON);
}

/// One leaf stands open against the wall, and the other lies on its straps.
fn doors(site: &mut Site) {
    let size = [900, 2900];
    let hinge = [MIDDLE - GATE / 2 - 20, DOOR + WALL / 2, FLOOR + 20];
    for seat in leaf(hinge, -1, size, 0, BRONZE) {
        site.add(seat, 0.);
    }
    let flat = [MIDDLE + 1180, 7360, FLOOR];
    let turned = Frame {
        at: [0.; 3],
        turn: about(0, FRAC_PI_2),
    };
    let on = Frame {
        at: flat.map(|v| f32::from(v) * 1e-3),
        turn: about(2, -0.09),
    };
    let on = site.plan.lattice(turned.on(&on));
    for seat in leaf([0; 3], 1, size, 0, BRONZE) {
        site.plan.seats.push(seat.on(on));
    }
}

/// The height of a tripod.
const HIGH: i16 = 1150;

/// A bowl of bronze on a band that three legs carry. Each of them is three rods on
/// one paw.
fn tripod(plan: &mut Plan, on: u16) {
    static PAW: [[f32; 2]; 5] = [[0., 0.9], [0.25, 1.], [0.6, 0.72], [0.75, 0.6], [1., 0.66]];
    static BOWL: [[f32; 2]; 5] = [[0., 0.80], [0.2, 0.88], [0.7, 0.97], [0.8, 1.], [1., 1.]];
    static BAND: [[f32; 2]; 6] = [
        [0., 0.96],
        [0.2, 1.],
        [0.3, 0.97],
        [0.7, 0.97],
        [0.8, 1.],
        [1., 0.96],
    ];
    // From the axis to a paw and to the band, and up.
    const FOOT: [f32; 2] = [330., 120.];
    const TOP: [f32; 2] = [235., 960.];
    let round = |profile| Form::Round { profile, flutes: 0 };
    let put = |plan: &mut Plan, on: u16, at, size, form| {
        let seat = Seat::new(at, size, Iron).form(form);
        plan.seats.push(seat.paint(BRONZE).on(on));
    };
    for i in 0..3 {
        let leg = plan.spot(on, [0; 3], TAU / 3. * i as f32);
        put(
            plan,
            leg,
            [-55, FOOT[0] as i16 - 55, 0],
            [110, 110, FOOT[1] as i16],
            round(&PAW),
        );
        for side in [-1., 0., 1.] {
            let (s, c) = (0.62_f32 * side).sin_cos();
            let from = [26. * side, FOOT[0], FOOT[1]];
            let to = [TOP[0] * s, TOP[0] * c, TOP[1]];
            let [x, y, z]: [f32; 3] = std::array::from_fn(|k| to[k] - from[k]);
            let back = plan.part(leg, from.map(|v| v as i16), about(0, (-y).atan2(z)));
            let high = z.hypot(y);
            let rod = plan.part(back, [0; 3], about(1, x.atan2(high)));
            put(
                plan,
                rod,
                [-10, -10, 0],
                [20, 20, high.hypot(x) as i16],
                Form::Block,
            );
        }
    }
    let low = TOP[1] as i16;
    put(plan, on, [-260, -260, low], [520, 520, 60], round(&BAND));
    put(
        plan,
        on,
        [-300, -300, low + 60],
        [600, 600, HIGH - low - 60],
        round(&BOWL),
    );
}
