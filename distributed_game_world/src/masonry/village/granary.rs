//! A granary on stones like mushrooms, which no mouse gets around, with a lantern
//! for the air on its roof. Its frame is oak: with bricks between the timbers under
//! tiles, or behind boards under shingles.
use super::framed::{Fill, Framed, POST};
use super::pyramid::{Pyramid, CURB};
use super::roof::Cover;
use super::*;
use Material::{Limestone, Oak, Pine, Sandstone};

/// How high the stones are, and the lower part of them.
const STONES: i16 = GRASS + 560;
const STEM: i16 = GRASS + 420;
static FOOT: [[f32; 2]; 3] = [[0., 1.], [0.5, 0.80], [1., 0.70]];
static HEAD: [[f32; 2]; 5] = [[0., 0.80], [0.25, 0.97], [0.5, 1.], [0.8, 0.86], [1., 0.62]];

pub fn granary(yard: &mut Yard, village: Village) {
    let side = village.size[0] * MM;
    let bricks = village.region == Region::Meadow;
    let courses = if side > 2300 { 9 } else { 8 };

    // The stones stand below where the timbers of the sill cross.
    let at = if side > 2100 {
        vec![POST, side / 2, side - POST]
    } else {
        vec![POST, side - POST]
    };
    for &x in &at {
        for &y in &at {
            for (half, up, profile) in [
                (190, [0, STEM], &FOOT[..]),
                (260, [STEM, STONES], &HEAD[..]),
            ] {
                let lo = [x - half, y - half, up[0]];
                let hi = [x + half, y + half, up[1]];
                yard.put(0, [lo, hi], Limestone).form = Form::Round { profile, flutes: 0 };
            }
        }
    }
    let size = [side; 2];
    let floor = yard.platform(size, &at, STONES);
    let top = yard.framed(&Framed {
        size,
        floor,
        courses,
        fill: if bricks { Fill::Bricks } else { Fill::Boards },
        door: true,
        lights: false,
    });
    steps(yard, side, floor);

    let open = 300;
    let roof = Pyramid {
        at: [side / 2; 2],
        half: side / 2,
        top,
        rise: 0.95,
        open,
        eaves: 300,
        timber: 110,
        cover: Cover::flat(village.region),
    };
    yard.frame(&roof);
    yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.corners(&roof);
    lantern(yard, &roof);
}

/// Slabs to step up on. They stand too far away for a mouse.
fn steps(yard: &mut Yard, side: i16, floor: i16) {
    let x = side / 2 / MM;
    let floor = floor / MM;
    let [first, second] = [floor / 3 + 2, floor * 2 / 3 + 1];
    for (wide, away, up) in [
        (14, [-8, -2], [0, first / 2]),
        (13, [-8, -2], [first / 2, first]),
        (12, [-5, -2], [first, second]),
    ] {
        let lo = [x - wide / 2, away[0], up[0]];
        let size = [wide, away[1] - away[0], up[1] - up[0]];
        yard.add(Seat::rough(lo, size, Sandstone));
    }
}

/// A frame on the roof with slats that let the air through, and a roof of its own.
fn lantern(yard: &mut Yard, below: &Pyramid) {
    const TALL: i16 = 520;
    const POST: i16 = 70;
    const SLAT: i16 = 85;
    let [x, y] = below.at;
    let half = below.open;
    let low = below.level(half) as i16;
    let top = low + TALL;
    for a in [-half, half - POST] {
        for b in [-half, half - POST] {
            let lo = [x + a, y + b, low];
            yard.put(0, [lo, [lo[0] + POST, lo[1] + POST, top]], Oak)
                .paint = GREY;
        }
    }
    let gap = half - POST;
    let apron = 190;
    let rise = 0.75;
    for side in 0..4_i16 {
        let on = below.toward(f32::from(side));
        let flat = yard.lattice(on);
        yard.put(
            flat,
            [[-gap, -half, low], [gap, -half + 24, low + apron]],
            Pine,
        )
        .paint = GREY;
        let tilted = yard.lattice(
            Frame {
                at: [0., f32::from(-half) * 1e-3, f32::from(low + apron) * 1e-3],
                turn: leans(rise),
            }
            .on(&on),
        );
        let lean = 1_f32.hypot(rise);
        for i in 0..4_i16 {
            let up = 10. + 72. * f32::from(i);
            let at = [up * rise / lean, up / lean].map(|v| v as i16);
            let lo = [-gap, at[0], at[1]];
            yard.put(tilted, [lo, [gap, at[0] + SLAT, at[1] + 13]], Pine)
                .paint = GREY;
        }
    }
    for side in [-1, 1] {
        let beside = |v: i16| {
            let a = v + side * (half - CURB / 2);
            [a - CURB / 2, a + CURB / 2]
        };
        let b = beside(y);
        yard.put(
            0,
            [[x - half, b[0], top], [x + half, b[1], top + CURB]],
            Oak,
        )
        .paint = GREY;
        let a = beside(x);
        let ends = [y - half + CURB, y + half - CURB];
        yard.put(0, [[a[0], ends[0], top], [a[1], ends[1], top + CURB]], Oak)
            .paint = GREY;
    }
    let roof = Pyramid {
        at: below.at,
        half,
        top: top + CURB,
        rise: 0.95,
        open: 0,
        eaves: 130,
        timber: 60,
        cover: Cover {
            tall: 250,
            shows: 110,
            ..below.cover
        },
    };
    yard.frame(&roof);
    yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.corners(&roof);
    yard.finial(&roof);
}
