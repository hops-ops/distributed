//! A potter's stall on a market: a counter under canvas on poles, with what is
//! for sale on it.
use super::roof::gable;
use super::*;
use crate::masonry::goods::{CLAY, CREAM, STONE};
use Material::{Ceramic, Glasswool, Oak, Pine, Sandstone};

/// How thick the posts are.
const POST: i16 = 90;
/// Where the posts begin on their stones.
const IN: i16 = 60;
/// Top of the counter, and of the posts.
const COUNTER: i16 = GRASS + 880;
const HEAD: i16 = GRASS + 1960;
const RISE: f32 = 0.62;
const EAVES: i16 = 330;
/// How thick the canvas is, and half of the angle that it sags by.
const THIN: i16 = 8;
const SAGS: f32 = 0.2;
const SPAR: i16 = 50;
/// Paint of canvas: undyed, and with stripes of madder, of weld and of woad.
const CANVAS: u8 = 20;

static JUG: [[f32; 2]; 7] = [
    [0., 0.52],
    [0.10, 0.62],
    [0.38, 1.],
    [0.58, 0.94],
    [0.78, 0.50],
    [0.90, 0.46],
    [1., 0.58],
];
static CROCK: [[f32; 2]; 5] = [[0., 0.74], [0.3, 0.98], [0.75, 1.], [0.9, 0.86], [1., 0.96]];
static BOWL: [[f32; 2]; 4] = [[0., 0.38], [0.15, 0.42], [0.7, 0.88], [1., 1.]];

pub fn stall(yard: &mut Yard, village: Village) {
    let [long, deep] = village.size.map(|v| v * MM);
    let bays = if long > 2100 { 2 } else { 1 };
    frame(yard, [long, deep], bays);
    let dye = match village.region {
        Region::Highlands => CANVAS,
        Region::Meadow => CANVAS + 1,
        Region::Steppe => CANVAS + 2,
        Region::Forest => CANVAS + 3,
    };
    canvas(yard, [long, deep], bays, dye);
    counter(yard, [long, deep]);
    wares(yard, [long, deep]);
}

/// Four posts on stones, with plates, ties and a pole along the ridge.
fn frame(yard: &mut Yard, [long, deep]: [i16; 2], bays: i16) {
    let ends = |side: i16| [[IN, IN + POST], [side - IN - POST, side - IN]];
    for x in ends(long) {
        for y in ends(deep) {
            let at = [x[0] / MM, y[0] / MM].map(|v| v.max(0));
            yard.add(Seat::rough([at[0], at[1], 0], [3, 3, FLOOR], Sandstone));
            let seat = [[x[0], y[0], FLOOR * MM], [x[1], y[1], HEAD]];
            yard.put(0, seat, Oak).paint = GREY;
        }
    }
    let top = HEAD + POST;
    for y in ends(deep) {
        let seat = [[-40, y[0], HEAD], [long + 40, y[1], top]];
        yard.put(0, seat, Oak).paint = GREY;
    }
    // The spars rest on the plates, and on a pole that two short posts carry.
    let middle = deep / 2;
    let [y0, y1] = [IN + POST, deep - IN - POST];
    let ridge = plane() + RISE * f32::from(middle);
    let under = (ridge - f32::from(SPAR) * lean()) as i16 + 12;
    for x in ends(long) {
        let seat = [[x[0], y0, HEAD], [x[1], y1, top]];
        yard.put(0, seat, Oak).paint = GREY;
        let seat = [[x[0], middle - 40, top], [x[1], middle + 40, under - 70]];
        yard.put(0, seat, Oak).paint = GREY;
    }
    let seat = [
        [-90, middle - 35, under - 70],
        [long + 90, middle + 35, under],
    ];
    yard.put(0, seat, Oak).paint = GREY;
    for on in gable([long, deep], plane(), RISE) {
        let on = yard.lattice(on);
        for x in spars(long, bays) {
            let up = (f32::from(middle) * lean()) as i16;
            let seat = [[x - SPAR / 2, -EAVES, -SPAR], [x + SPAR / 2, up, 0]];
            yard.put(on, seat, Pine).paint = GREY;
        }
    }
}

fn lean() -> f32 {
    1_f32.hypot(RISE)
}

/// How high the upper side of the spars is over the outer face of the front.
fn plane() -> f32 {
    f32::from(HEAD + POST) + f32::from(SPAR) * lean() - RISE * f32::from(IN) - 8.
}

/// The middles of the spars.
fn spars(long: i16, bays: i16) -> impl Iterator<Item = i16> {
    let [a, b] = [SPAR / 2 - 40, long + 40 - SPAR / 2];
    (0..=bays).map(move |i| a + i * (b - a) / bays)
}

/// Canvas that sags from spar to spar, and tongues of it along both eaves.
fn canvas(yard: &mut Yard, [long, deep]: [i16; 2], bays: i16, dye: u8) {
    let spars: Vec<_> = spars(long, bays).collect();
    let half = (spars[1] - spars[0]) / 2;
    let radius = f32::from(half) / SAGS.sin();
    let inner = radius - f32::from(THIN);
    let form = Form::Arc {
        half: SAGS,
        inner: inner / radius,
        lean: 0.,
    };
    let high = (radius - inner * SAGS.cos()) as i16;
    let up = (f32::from(deep / 2) * lean()) as i16;
    // Its hollow side is up.
    let over = Frame {
        at: [0.; 3],
        turn: [0., 1., 0., 0.],
    };
    for slope in gable([long, deep], plane(), RISE) {
        let on = yard.lattice(over.on(&slope));
        for x in spars.windows(2) {
            let lo = [-x[1], -EAVES, -THIN];
            let seat = yard.put(on, [lo, [-x[0], up, high - THIN]], Glasswool);
            seat.paint = dye;
            seat.form = form;
        }
        // A pole under the ends of the spars, and the tongues hang from it.
        let on = yard.lattice(slope);
        let [a, b] = [spars[0] - SPAR / 2, spars[spars.len() - 1] + SPAR / 2];
        let pole = [[a, -EAVES, -SPAR - 40], [b, 50 - EAVES, -SPAR]];
        yard.put(on, pole, Pine).paint = GREY;
        let hem = Frame {
            at: [0., f32::from(-EAVES) * 1e-3, f32::from(-SPAR - 40) * 1e-3],
            turn: leans(-RISE),
        };
        let hang = yard.lattice(over.on(&hem.on(&slope)));
        let n = (b - a) / 150;
        let at = |i: i16| -(a + (i32::from(b - a) * i32::from(i) / i32::from(n)) as i16);
        for i in 0..n {
            let lo = [at(i + 1), -THIN, -60];
            let seat = yard.put(hang, [lo, [at(i), 0, 150]], Glasswool);
            // Every other one shows a stripe.
            seat.paint = if i % 2 == 0 { dye } else { CANVAS };
            seat.form = Form::Point(0.62);
        }
    }
}

/// Boards on two or three bearers between the front posts and legs of their own,
/// and boards before it.
fn counter(yard: &mut Yard, [long, _]: [i16; 2]) {
    let [a, b] = [IN + POST, long - IN - POST];
    let low = COUNTER - 28;
    let n = if long > 2100 { 2 } else { 1 };
    let far = IN + 390;
    for i in 0..=n {
        let x = a + i * (b - a - 60) / n;
        yard.put(0, [[x, -80, low - 90], [x + 60, far, low]], Oak)
            .paint = GREY;
        let leg = [[x, far - 60, 0], [x + 60, far, low - 90]];
        yard.put(0, leg, Oak).paint = GREY;
        // The posts carry the front of the outer ones.
        if i > 0 && i < n {
            let leg = [[x, IN, 0], [x + 60, IN + 60, low - 90]];
            yard.put(0, leg, Oak).paint = GREY;
        }
    }
    for (y, x) in [
        ([-95, IN - 3], [-30, long + 30]),
        ([IN + 2, IN + POST - 2], [a, b]),
        ([IN + POST + 3, IN + 245], [10, long - 20]),
        ([IN + 249, IN + 400], [0, long - 5]),
    ] {
        yard.put(0, [[x[0], y[0], low], [x[1], y[1], COUNTER]], Pine)
            .paint = GREY;
    }
    let mut up = GRASS + 120;
    while up + 150 < low - 90 {
        let wide = yard.roll([150, 195]).min(low - 96 - up);
        yard.put(0, [[4, IN - 24, up], [long - 6, IN, up + wide]], Pine)
            .paint = GREY;
        up += wide + 6;
    }
}

/// Jugs, crocks and bowls on the counter, and crates behind it.
fn wares(yard: &mut Yard, [long, deep]: [i16; 2]) {
    let mut x = 40;
    while x < long - 230 {
        let (profile, wide, tall): (&'static [[f32; 2]], _, _) = match yard.roll([0, 5]) {
            0..=2 => (&JUG, [150, 200], [240, 330]),
            3 => (&CROCK, [190, 240], [190, 260]),
            _ => (&BOWL, [220, 290], [80, 110]),
        };
        let [wide, tall] = [yard.roll(wide), yard.roll(tall)];
        let y = if yard.chance() < 0.5 {
            IN + POST + 8
        } else {
            IN + 392 - wide
        };
        // Some place stays free for who buys one.
        if yard.chance() < 0.8 {
            let seat = [[x, y, COUNTER], [x + wide, y + wide, COUNTER + tall]];
            let glaze = [CLAY, STONE, CREAM]
                [usize::from(yard.chance() < 0.6) + usize::from(yard.chance() < 0.4)];
            let seat = yard.put(0, seat, Ceramic);
            seat.paint = VESSEL + glaze;
            seat.form = Form::Round { profile, flutes: 0 };
        }
        x += wide + yard.roll([12, 60]);
    }
    let back = deep - 60;
    if back < IN + 390 + 480 {
        return;
    }
    let wide = yard.roll([440, 500]);
    // Between the stones of the posts.
    let n = ((long - 540) / (wide + 40)).min(2);
    let x = yard.roll([270, long - 270 - n * (wide + 40)]);
    let y = back - 340;
    for i in 0..n {
        let at = [x + i * (wide + 40), y, 0];
        crate_of_slats(yard, at, [wide, 340, GRASS + 270]);
    }
    if n > 1 {
        crate_of_slats(yard, [x + 90, y, GRASS + 270], [wide, 330, 270]);
    }
}

/// An open one: two ends with slats nailed to them, and boards at the bottom.
fn crate_of_slats(yard: &mut Yard, [x, y, z]: [i16; 3], [wide, deep, tall]: [i16; 3]) {
    const THIN: i16 = 16;
    const HIGH: i16 = 270;
    let low = z + tall - HIGH;
    let mut put = |lo: [i16; 3], hi: [i16; 3]| yard.put(0, [lo, hi], Pine).paint = GREY;
    for a in [x + THIN, x + wide - 2 * THIN] {
        put([a, y + THIN, z], [a + THIN, y + deep - THIN, z + tall]);
    }
    for a in [y, y + deep - THIN] {
        for up in [0, 95, 190] {
            put([x, a, low + up], [x + wide, a + THIN, low + up + 78]);
        }
    }
    put(
        [x + 2 * THIN, y + THIN, low],
        [x + wide - 2 * THIN, y + deep - THIN, low + THIN],
    );
}
