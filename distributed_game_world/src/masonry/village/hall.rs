//! The hall of a guild: a room of oak timbers on posts, or on piers of stone where
//! there is little oak, with space for a market below.
use super::framed::{Fill, Framed, POST, SILL};
use super::roof::{timber, Cover, Roof};
use super::well::pier;
use super::*;
use std::f32::consts::FRAC_1_SQRT_2;
use Material::{Limestone, Oak, Pine};

/// How far the room reaches out over the posts, in front and behind.
const JETTY: i16 = 320;
const HEAD: i16 = 34 * MM;
/// How thick the posts and the beams on them are, and the struts between.
const THICK: i16 = 200;
const STRUT: i16 = 110;
const RISE: f32 = 1.;
const VERGE: i16 = 240;
const PLANK: i16 = 25;

pub fn hall(yard: &mut Yard, village: Village) {
    let size = village.size.map(|v| v * MM);
    let [long, deep] = size;
    let region = village.region;
    let bays = (long + 600) / 1900;
    let xs: Vec<_> = (0..=bays)
        .map(|i| {
            let along = i32::from(i) * i32::from(long - 6 * MM) / i32::from(bays);
            (along as i16 / MM + 3) * MM
        })
        .collect();
    // Where the posts stand, with their middles on the lattice of the stones.
    let half = THICK / 2;
    let rows = [JETTY / MM + 1, (deep - JETTY) / MM - 1].map(|y| y * MM);
    for &x in &xs {
        for y in rows {
            if region == Region::Steppe {
                pier(yard, [x / MM - 2, y / MM - 2], 5, HEAD / MM, stone(region));
                continue;
            }
            let foot = [[x - 170, y - 170, 0], [x + 170, y + 170, GRASS + 140]];
            yard.put(0, foot, Limestone);
            let post = [
                [x - half, y - half, GRASS + 140],
                [x + half, y + half, HEAD],
            ];
            yard.put(0, post, Oak).paint = GREY;
        }
    }
    // Along the front and the back, and across these.
    for y in rows {
        let beam = [[0, y - half, HEAD], [long, y + half, HEAD + THICK]];
        yard.put(0, beam, Oak).paint = GREY;
    }
    let low = HEAD + THICK;
    let mut across = xs.clone();
    across.extend(xs.windows(2).map(|x| (x[0] + x[1]) / 2));
    for x in across {
        let beam = [[x - 80, 0, low], [x + 80, deep, low + 180]];
        yard.put(0, beam, Oak).paint = GREY;
    }
    if region != Region::Steppe {
        struts(yard, &xs, rows, low);
    }
    let sills = [SILL / 2, deep / 2, deep - SILL / 2];
    let floor = yard.platform(size, &sills, low + 180);
    let top = yard.framed(&Framed {
        size,
        floor,
        courses: 11,
        fill: if region == Region::Meadow {
            Fill::Bricks
        } else {
            Fill::Lime
        },
        door: false,
        lights: true,
    });

    let n = (long - 200) / 640 + 1;
    let couples = (0..=n)
        .map(|i| 100 + (i32::from(long - 200) * i32::from(i) / i32::from(n)) as i16)
        .collect();
    let roof = Roof {
        size,
        top,
        rise: RISE,
        couples,
        over: [-VERGE, long + VERGE],
        eaves: 330,
        timber: timber(village.size[1], RISE),
        cover: Cover::flat(region),
    };
    let slopes = yard.deck(&roof);
    let rows = yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    if roof.cover.what == Material::Shingle {
        yard.capped(&roof, rows);
    } else {
        yard.ridge(&roof);
    }
    for [from, to] in [
        [roof.over[0], roof.over[0] + 24],
        [roof.over[1] - 24, roof.over[1]],
    ] {
        yard.verge(slopes, &roof, [from, to]);
    }
    for x in [[-PLANK, 0], [long, long + PLANK]] {
        for y in yard.lengths([0, deep], [150, 210], &[], 0).windows(2) {
            let high = [y[0], y[1]].map(|y| roof.level(f32::from(y)));
            let high = high[0].min(high[1]) as i16 - 10;
            yard.put(0, [[x[0], y[0], top - 100], [x[1], y[1] - 3, high]], Pine)
                .paint = GREY;
        }
    }
    let wall = f32::from(POST);
    yard.plan.halls.push(Hall {
        frame: 0,
        from: [POST, POST, floor],
        to: [long - POST, deep - POST, roof.level(wall) as i16],
        pitch: roof.rise,
        between: None,
        ahead: None,
    });
}

/// From the posts up to the beams, along the front and across.
fn struts(yard: &mut Yard, xs: &[i16], rows: Span, low: i16) {
    let near = f32::from(THICK / 2);
    let mut lean = |plane: Frame, way: f32, high: i16, far: f32| {
        let high = f32::from(high);
        let ends = [[way * near, high - far], [way * far, high]];
        yard.strut(&plane, ends, [-35, 35], STRUT, |[u, z]| {
            way * u > near && z < high
        });
    };
    for (i, &x) in xs.iter().enumerate() {
        for (row, y) in rows.into_iter().enumerate() {
            let at = [x, y, 0].map(|v| f32::from(v) * 1e-3);
            for way in [-1_i16, 1] {
                // Not where there is no beam.
                if (i == 0 && way < 0) || (i + 1 == xs.len() && way > 0) {
                    continue;
                }
                lean(Frame::level(at), f32::from(way), HEAD, 620.);
            }
            let turn = [0., 0., FRAC_1_SQRT_2, FRAC_1_SQRT_2];
            let way = if row == 0 { 1. } else { -1. };
            lean(Frame { at, turn }, way, low, 780.);
        }
    }
}
