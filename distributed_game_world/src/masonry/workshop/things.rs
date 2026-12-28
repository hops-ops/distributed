//! What was left behind when the work stopped.
use super::*;
use crate::masonry::{
    goods::{self, Thing},
    material::{DRUM, LIT, SHADE, STEEL},
    Material::{Iron, Plywood, Tin},
};
use std::f32::consts::{FRAC_PI_2, PI};

type Profile = &'static [[f32; 2]];
static ROD: Profile = &[[0., 1.], [1., 1.]];

pub fn things(works: &mut Works, key: u32) {
    // What is on another lattice than the walls takes a frame of its own.
    let plan = &mut works.plan;
    bench(plan);
    tools(plan);
    shelves(plan, key);
    drill(plan);
    stove(plan);
    for (at, turn) in [([1500, 780, FLOOR], 20), ([820, 900, FLOOR], 75)] {
        drum(plan, (at, turn), DRUM + (turn == 75) as u8);
    }
    let mut lies = Thing::new(plan, ([7250, 1650, FLOOR + 289], 24));
    let mut lies = lies.leaning(0., [-440, 0], FRAC_PI_2);
    lies.round(&BARREL, 585, [0, 880], Tin, DRUM + 2);
    for y in [2 * BAY / 2 + 150, 2 * BAY + 150] {
        for x in [2600, 6400] {
            lamp(plan, [x, y - 37]);
        }
    }
    hook(plan);
    loft(plan, key);
    yard(plan);
    litter(plan, key);
}

static BARREL: [[f32; 2]; 16] = [
    [0., 0.985],
    [0.004, 1.],
    [0.02, 1.],
    [0.026, 0.975],
    [0.325, 0.975],
    [0.335, 1.],
    [0.350, 1.],
    [0.360, 0.975],
    [0.650, 0.975],
    [0.660, 1.],
    [0.675, 1.],
    [0.685, 0.975],
    [0.974, 0.975],
    [0.980, 1.],
    [0.996, 1.],
    [1., 0.985],
];

fn drum(plan: &mut Plan, spot: goods::Spot, paint: u8) {
    Thing::new(plan, spot).round(&BARREL, 585, [0, 880], Tin, paint);
}

/// Planks on heavy legs along the wall below the tools, with a vice.
fn bench(plan: &mut Plan) {
    let (y, long, top) = (3300, 2300, 880);
    // Its front is toward the shop.
    let mut on = Thing::new(plan, ([COLUMN, y, FLOOR], 90));
    // So x runs along the wall from here, and y into it, below 0 into the shop.
    let mut wood = |at: [i16; 3], size: [i16; 3]| {
        on.block(at, size, Pine, 3);
    };
    for x in [60, long - 160] {
        for y in [-680, -110] {
            wood([x, y, 0], [100, 90, top - 60]);
        }
        wood([x + 20, -590, top - 180], [60, 480, 120]);
        wood([x + 20, -590, 160], [60, 480, 90]);
    }
    for (i, y) in [-730, -545, -365, -180].into_iter().enumerate() {
        wood([0, y, top - 60], [long, [181, 176, 181, 180][i], 60]);
    }
    for y in [-560, -350] {
        wood([20, y, 250], [long - 40, 200, 28]);
    }
    // The vice: a fixed jaw on its foot, a slide, and the other jaw.
    let mut on = on.leaning(0., [-600, top], 0.);
    let mut iron = |at: [i16; 3], size: [i16; 3], paint| {
        on.block(at, size, Iron, paint);
    };
    iron([430, -70, 0], [170, 190, 28], 0);
    iron([465, -40, 28], [100, 130, 70], 0);
    iron([440, -40, 98], [150, 66, 92], 0);
    iron([478, -190, 60], [74, 150, 60], 0);
    iron([440, -150, 120], [150, 60, 70], 0);
    let mut turned = on.leaning(0., [-190, 86], -FRAC_PI_2);
    let mut screw = |x: i16, wide: i16, z: [i16; 2]| {
        let at = [515 + x - wide / 2, -wide / 2, z[0]];
        turned
            .block(at, [wide, wide, z[1] - z[0]], Iron, STEEL)
            .form = Form::Round {
            profile: ROD,
            flutes: 0,
        };
    };
    screw(0, 34, [0, 60]);
    on.block([365, -246, 80], [300, 14, 14], Iron, STEEL);
    // What nobody put away.
    let on = [COLUMN, y, FLOOR + top];
    let at = |x: i16, y: i16| [on[0] + y, on[1] + x, on[2]];
    goods::caddy(plan, (at(1250, 190), 10), [110, 150], 1);
    goods::caddy(plan, (at(1390, 230), 70), [90, 110], 0);
    goods::pot(plan, (at(1520, 150), 0), [120, 130], (Tin, STEEL));
    goods::kettle(plan, (at(1850, 260), 200), 1);
    goods::mug(plan, (at(2020, 420), 130), goods::CREAM, false);
    goods::newspaper(plan, (at(1500, 520), 100));
    goods::carton(plan, (at(240, 260), 96), [280, 200, 170], 0);
    hammer(plan, (at(1100, 460), 40), 0);
    goods::carton(
        plan,
        ([on[0] + 300, on[1] + 700, FLOOR + 278], 82),
        [420, 300, 260],
        0,
    );
    goods::pot(
        plan,
        ([on[0] + 330, on[1] + 1300, FLOOR + 278], 0),
        [280, 260],
        (Tin, 1),
    );
    let at = goods::stand(plan, ([1420, y + 1500, FLOOR], 30));
    plan.stool(at, 560, (Pine, 0));
}

/// A hammer that lies, or hangs from its head.
fn hammer(plan: &mut Plan, spot: goods::Spot, up: i16) {
    let mut on = Thing::new(plan, spot);
    on.block([-14, -150, up], [28, 260, 22], Pine, goods::CARVED);
    on.block([-55, 110, up], [110, 32, 32], Iron, 0);
}

/// A board on the wall, with a place for each tool. Some are gone.
fn tools(plan: &mut Plan) {
    // Its middle on the blocks, looking into the shop.
    let wall = WALL[1];
    let mut on = Thing::new(plan, ([wall, 4450, FLOOR + 1720], -90));
    let board = 18;
    on.block([-1000, 0, -420], [2000, board, 840], Plywood, 0);
    let mut iron = |at: [i16; 2], size: [i16; 2], paint: u8| {
        on.block([at[0], board, at[1]], [size[0], 10, size[1]], Iron, paint);
    };
    // Spanners, each longer than the last.
    for i in 0..8 {
        let long = 130 + 24 * i;
        let x = -930 + 62 * i;
        iron([x + 8, 340 - long], [16, long], 0);
        iron([x, 340], [32, 34], 0);
        iron([x + 2, 312 - long], [28, 28], 0);
    }
    // Files and chisels.
    for i in 0..5 {
        let x = -900 + 74 * i;
        iron([x, -300], [18, 170], 0);
    }
    // A square, a pair of compasses.
    iron([-340, 60], [300, 34], 0);
    iron([-74, -180], [34, 240], 0);
    let mut both = |at: [i16; 3], size: [i16; 3], material, paint| {
        on.block([at[0], board + at[1], at[2]], size, material, paint);
    };
    for i in 0..5 {
        both([-908 + 74 * i, 0, -130], [34, 30, 90], Pine, 3);
    }
    // Saws.
    for (x, z) in [(60, 250), (60, 40)] {
        both([x, 0, z], [430, 4, 90], Iron, STEEL);
        both([x + 430, 0, z - 20], [110, 24, 120], Pine, 3);
    }
    // Hammers, by their heads.
    for (i, wide) in [120, 96, 150].into_iter().enumerate() {
        let x = 690 + 130 * i as i16;
        both([x - wide / 2, 0, 230], [wide, 34, 34], Iron, 0);
        both([x - 13, 4, -90], [26, 24, 320], Pine, 3);
    }
    // A coil of wire, and belts of the machines that are gone.
    for (x, wide) in [(200, 240), (480, 300), (760, 210)] {
        let mut round = on.leaning(0., [board, -230], -FRAC_PI_2);
        let at = [x - wide / 2, -wide / 2, 0];
        round.block(at, [wide, wide, 26], Iron, 0).form = Form::Round {
            profile: &[[0., 0.9], [0.5, 1.], [1., 0.9]],
            flutes: 0,
        };
    }
}

/// Angles with boards on them, and boxes and tins on those.
fn shelves(plan: &mut Plan, key: u32) {
    let [x, y] = [8180, 480];
    let (long, deep) = (2200, 480);
    let mut on = Thing::new(plan, ([x, y, FLOOR], 0));
    let post = |a: i16, b: i16, up: [i16; 2]| [[a, b, up[0]], [40, 40, up[1] - up[0]]];
    let levels = [140, 560, 980, 1400];
    let mut from = 0;
    for z in levels {
        for a in [0, deep - 40] {
            for b in [0, long - 40] {
                let [at, size] = post(a, b, [from, z]);
                on.block(at, size, Steel, GREEN);
            }
        }
        on.block([0, 0, z], [deep, long, 28], Pine, 3);
        from = z + 28;
    }
    let level = |i: usize| FLOOR + levels[i] + 28;
    let roll = |k: u32| roll(key ^ 0x5e1f, k);
    let mut n = 0;
    for (i, _) in levels.iter().enumerate() {
        let mut at = 130;
        while at < long - 180 {
            n += 8;
            let turn = (roll(n) * 24.) as i16 - 12;
            let spot = |wide: i16| {
                (
                    [
                        x + 230 + (roll(n + 1) * 60.) as i16,
                        y + at + wide / 2,
                        level(i),
                    ],
                    turn,
                )
            };
            let high = if i == 3 { 420 } else { 330 };
            let wide = match (roll(n + 2) * 8.) as u8 {
                0 | 1 => {
                    let size = [
                        300,
                        330 + (roll(n + 3) * 90.) as i16,
                        high - 80 - (roll(n + 4) * 120.) as i16,
                    ];
                    crate_of(plan, spot(size[1]), size);
                    size[1]
                }
                2 => {
                    let size = [280, 260, 200 + (roll(n + 3) * 90.) as i16];
                    goods::carton(plan, spot(260), size, (roll(n + 4) * 5.) as u8);
                    260
                }
                3 | 4 => {
                    goods::caddy(plan, spot(170), [170, 190], (roll(n + 3) * 2.) as u8);
                    170
                }
                5 => {
                    goods::pot(plan, spot(230), [230, 240], (Tin, STEEL));
                    230
                }
                6 => {
                    goods::bottle(plan, spot(90), [90, 270], goods::OIL);
                    90
                }
                _ => 200,
            };
            at += wide + 40 + (roll(n + 5) * 90.) as i16;
        }
    }
}

/// A box of thin boards.
fn crate_of(plan: &mut Plan, spot: goods::Spot, [wide, long, high]: [i16; 3]) {
    let mut on = Thing::new(plan, spot);
    let at = [-wide / 2, -long / 2];
    const THIN: i16 = 16;
    on.block([at[0], at[1], 0], [wide, long, THIN], Pine, goods::CARVED);
    let half = (high - THIN) / 2;
    for z in [THIN, THIN + half] {
        for x in [at[0], -at[0] - THIN] {
            on.block([x, at[1], z], [THIN, long, half], Pine, 3);
        }
        for y in [at[1], -at[1] - THIN] {
            let size = [wide - 2 * THIN, THIN, half];
            on.block([at[0] + THIN, y, z], size, Pine, 3);
        }
    }
}

/// A drill on its pillar.
fn drill(plan: &mut Plan) {
    let mut on = Thing::new(plan, ([8300, 4150, FLOOR], 90));
    let mut iron = |at: [i16; 3], size: [i16; 3], paint| {
        on.block(at, size, Steel, paint);
    };
    iron([-190, -250, 0], [380, 560, 70], GREEN);
    iron([-160, 0, 830], [320, 300, 45], GREEN);
    iron([-60, -190, 830], [120, 190, 90], GREEN);
    iron([-95, -290, 1340], [190, 520, 260], GREEN);
    iron([-70, -380, 1180], [140, 90, 330], GREEN);
    // Its pillar, the spindle with the chuck, and the motor behind.
    let mut round = |[x, y]: [i16; 2], wide: i16, z: [i16; 2], profile: Profile, paint: u8| {
        let (at, high) = ([x - wide / 2, y - wide / 2, z[0]], z[1] - z[0]);
        let seat = on.block(at, [wide, wide, high], Steel, paint);
        // One voxel would make a square of what is round.
        let grid = [2, 2, (high / 120).max(1) as u8];
        (seat.grid, seat.cells) = (grid, Cells::full(grid.map(usize::from).iter().product()));
        seat.form = Form::Round { profile, flutes: 0 };
    };
    round([0, -130], 96, [70, 830], ROD, BRIGHT);
    round([0, -130], 96, [920, 1340], ROD, BRIGHT);
    round([0, 140], 60, [1230, 1340], ROD, BRIGHT);
    round(
        [0, 140],
        46,
        [1130, 1230],
        &[[0., 0.4], [0.4, 1.], [1., 1.]],
        BRIGHT,
    );
    round([0, 140], 14, [1010, 1130], ROD, BRIGHT);
    round(
        [0, 60],
        330,
        [1600, 1660],
        &[[0., 1.], [0.6, 1.], [1., 0.9]],
        GREEN,
    );
    // Three spokes to pull it down.
    let mut side = on.leaning(-FRAC_PI_2, [95, 1440], 0.);
    side.block([-8, 0, -240], [16, 16, 480], Steel, BRIGHT);
    side.block([8, 0, -8], [230, 16, 16], Steel, BRIGHT);
}

/// Of cast iron, with a pipe through the roof.
fn stove(plan: &mut Plan) {
    let spot = ([760, 7450, FLOOR], 90);
    let mut on = Thing::new(plan, spot);
    for turn in 0..4_i8 {
        let mut leg = on.leaning(PI / 4. + FRAC_PI_2 * f32::from(turn), [170, 0], 0.);
        leg.block([-20, -20, 0], [40, 40, 150], Iron, 0);
    }
    let body: Profile = &[
        [0., 0.88],
        [0.04, 0.96],
        [0.10, 0.96],
        [0.11, 0.84],
        [0.30, 0.98],
        [0.48, 1.],
        [0.66, 0.90],
        [0.80, 0.74],
        [0.81, 0.86],
        [0.86, 0.86],
        [0.87, 0.70],
        [0.96, 0.62],
        [1., 0.34],
    ];
    on.round(body, 520, [150, 1010], Steel, 0);
    on.block([-90, -272, 420], [180, 24, 190], Iron, 0);
    on.block([-105, -248, 230], [210, 22, 90], Iron, 0);
    let pipe: Profile = &[[0., 1.], [0.93, 1.], [0.94, 1.06], [1., 1.06]];
    let top = steel::under(760) + 800;
    let mut from = 1010;
    while FLOOR + from < top {
        let to = (from + 980).min(top - FLOOR);
        on.round(pipe, 150, [from, to], Steel, 0);
        from = to;
    }
    let hat: Profile = &[[0., 1.], [0.1, 1.], [1., 0.08]];
    on.round(hat, 300, [from, from + 130], Steel, 0);
    // What was to burn in it.
    let spot = ([1330, 7900, FLOOR], 100);
    goods::billets(plan, spot, 5);
    goods::pot(plan, ([1300, 7100, FLOOR], 0), [300, 330], (Tin, STEEL));
}

/// Enamel on a rod, from the tie of a truss.
fn lamp(plan: &mut Plan, [x, y]: [i16; 2]) {
    let foot = EAVE + 12 - 900;
    let mut on = Thing::new(plan, ([x, y, foot], 0));
    on.round(ROD, 20, [150, 900], Iron, 0);
    let shade: Profile = &[
        [0., 1.],
        [0.06, 1.],
        [0.10, 0.96],
        [0.40, 0.62],
        [0.60, 0.30],
        [0.70, 0.24],
        [1., 0.22],
    ];
    on.round(shade, 400, [0, 150], Tin, SHADE);
    let bulb: Profile = &[[0., 0.3], [0.2, 0.85], [0.45, 1.], [0.8, 0.8], [1., 0.6]];
    on.round(bulb, 90, [-75, 0], Glass, LIT);
}

/// A block with its chain, on a trolley under the joist.
fn hook(plan: &mut Plan) {
    let top = EAVE + 12 - 200;
    let spot = ([LONG / 2, 4350, 0], 0);
    // Two sheaves between cheeks. They come first, as a contact is felt out from
    // what is laid later, and a link of the chain is finer.
    let mut on = Thing::new(plan, spot);
    let mut cheeks = on.leaning(0., [-40, top - 1568], -FRAC_PI_2);
    let disc: Profile = &[[0., 0.9], [0.12, 1.], [0.88, 1.], [1., 0.9]];
    cheeks.round(disc, 260, [-80, 0], Steel, LEAD);
    let mut on = Thing::new(plan, spot);
    for x in [-75, 57] {
        on.block([x, -110, top - 60], [18, 220, 160], Steel, LEAD);
    }
    on.block([-57, -90, top - 60], [114, 180, 40], Steel, LEAD);
    let drum: Profile = &[[0., 0.7], [0.15, 1.], [0.85, 1.], [1., 0.7]];
    on.round(drum, 210, [top - 320, top - 60], Iron, 0);
    for x in [-40, 40] {
        on.block([x - 14, -14, top - 1450], [28, 28, 1130], Steel, BRIGHT);
    }
    // The hook turns below this.
    on.block([-50, -35, top - 1770], [100, 70, 80], Steel, LEAD);
    let mut hook = Thing::new(plan, ([LONG / 2, 4350, top - 1970], 0));
    // With the collar on which it turns.
    let shank: Profile = &[[0., 1.], [0.35, 1.], [0.4, 0.55], [1., 0.55]];
    hook.round(shank, 96, [110, 200], Steel, BRIGHT);
    for turn in [0.35, 0.95] {
        goods::bow(
            &mut hook.leaning(0., [0, 13], turn * PI),
            [46, 250],
            (Steel, BRIGHT),
        );
    }
}

/// Up there lies what might be of use one day.
fn loft(plan: &mut Plan, key: u32) {
    let roll = |k: u32| roll(key ^ 0x10f7, k);
    for (i, [x, y]) in [[900, 10950], [1500, 11050], [2150, 10900], [930, 10250]]
        .into_iter()
        .enumerate()
    {
        let turn = (roll(i as u32) * 16.) as i16 - 8;
        crate_of(plan, ([x, y, LOFT], turn), [460, 560, 380]);
    }
    crate_of(plan, ([1200, 11000, LOFT + 380], 6), [460, 560, 380]);
    drum(plan, ([7950, 11150, LOFT], 0), DRUM + 2);
    // Boards, some across the others.
    for i in 0..6 {
        let at = ([5200, 10950, LOFT + 40 * (i / 3)], 2 - 3 * (i / 3));
        let mut on = Thing::new(plan, at);
        on.block([-1500, -330 + 215 * (i % 3), 0], [3000, 205, 40], Pine, 3);
    }
    goods::sack(plan, ([3350, 11000, LOFT], 0), [420, 560]);
    goods::sack(plan, ([3500, 10450, LOFT], 0), [400, 500]);
}

/// Before the door.
fn yard(plan: &mut Plan) {
    drum(plan, ([3300, -560, FLOOR - 20], 0), DRUM + 1);
}

/// What fell and nobody swept up: panes below their windows, blocks, boards, and
/// a sheet of the roof, for which see [`steel::fallen`].
fn litter(plan: &mut Plan, key: u32) {
    let roll = |k: u32| roll(key ^ 0x7177, k);
    let part = |k: u32, [a, b]: Span| a + (roll(k) * f32::from(b - a)) as i16;
    let [near, far] = [COLUMN + 60, LONG - COLUMN - 60];
    // Along either side of the shop.
    let below = [
        (near, 1, [1400, 3000]),
        (far, -1, [2800, 3800]),
        (near, 1, [6200, 6900]),
        (far, -1, [6300, 8300]),
    ];
    const APART: i16 = 200;
    for (n, (x, side, along)) in below.into_iter().enumerate() {
        for i in 0..(along[1] - along[0]) / APART {
            let k = 100 * n as u32 + 8 * i as u32;
            let y = along[0] + i * APART;
            let at = [x + side * part(k, [60, 700]), y, FLOOR];
            let mut on = Thing::new(plan, (at, part(k + 2, [0, 360])));
            let mut flat = on.leaning(0., [0, 4], FRAC_PI_2);
            let [wide, high] = [part(k + 3, [60, 150]), part(k + 4, [50, 120])];
            let at = [-wide / 2, 0, -high / 2];
            let seat = flat.block(at, [wide, 4, high], Glass, GRIME);
            seat.form = Form::Slope([0.05, 1.]);
        }
    }
    for (i, (x, y, turn)) in [(3300, 11150, 24), (3900, 10900, 71), (1900, 6450, 12)]
        .into_iter()
        .enumerate()
    {
        let mut on = Thing::new(plan, ([x, y, FLOOR], turn));
        let seat = on.block([-200, -95, 0], [400, 190, 190], Concrete, CINDER);
        for n in 0..seat.volume() {
            // One corner of it is gone.
            let v = seat.voxel(n);
            let off: u8 = (0..3).map(|k| seat.grid[k] - 1 - v[k]).sum();
            if off < 2 + i as u8 % 2 {
                seat.cells.take(n);
            }
        }
    }
    for (at, turn, long) in [
        ([3800, 8050, FLOOR], 34, 1000),
        ([6600, 10880, FLOOR], 97, 1250),
    ] {
        let mut on = Thing::new(plan, (at, turn));
        on.block([-long / 2, -90, 0], [long, 180, 32], Pine, AGED);
    }
    for (at, turn) in [([1900, 5300, FLOOR], 160), ([4900, 9900, FLOOR], 20)] {
        goods::newspaper(plan, (at, turn));
    }
}
