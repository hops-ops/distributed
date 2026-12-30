//! What is left of the pillars of some hall: a column of drums or a pier of blocks,
//! on two steps. Many broke, and lost what was on top.
use super::{
    obelisk::steps,
    ruin::{column, DRUMS},
    *,
};

/// How far its foundations go down (mm).
pub const GROUND: i16 = 600;
/// How high they were, without what is below and on top (mm), and the layers of a pier.
const HIGH: i16 = 3000;
const LAYERS: i16 = 9;
/// The widest one that still stands whole.
const WHOLE: i16 = 1100;

pub fn pillar(yard: &mut Yard, village: Village) {
    let side = village.size[0] * MM;
    let what = match village.region {
        Region::Highlands => Material::Granite,
        Region::Steppe => Material::Sandstone,
        Region::Forest | Region::Meadow => Material::Limestone,
    };
    let round = yard.chance() < if what == Material::Granite { 0.3 } else { 0.65 };
    let tread = side / 13;
    let foot = steps(yard, side, 2, [tread, 170], GROUND, what);
    let wide = (side - 4 * tread) / 100 * 94;
    let whole = wide <= WHOLE && yard.chance() < 0.55;
    let lean = [0, 1].map(|_| 0.9 * (yard.chance() - 0.5));
    if round {
        let drums = if whole {
            DRUMS
        } else {
            usize::from(yard.chance() < 0.5)
        };
        let middle = [side / 2, side / 2, foot];
        column(yard, middle, [wide, HIGH / DRUMS as i16], drums, lean, what);
    } else {
        let broke = if whole {
            f32::from(i16::MAX)
        } else {
            f32::from(foot) + f32::from(HIGH) * (0.25 + 0.3 * yard.chance())
        };
        let there = |[x, y, z]: [f32; 3]| {
            let [x, y] = [x, y].map(|v| v - 0.5 * f32::from(side));
            z < broke + lean[0] * x + lean[1] * y
        };
        pier(yard, [side / 2, foot], wide, what, there);
    }
}

/// Two blocks in each layer, that lie across those below, between a foot and a cap.
fn pier(
    yard: &mut Yard,
    [middle, foot]: [i16; 2],
    wide: i16,
    what: Material,
    there: impl Fn([f32; 3]) -> bool,
) {
    let (mut z, mut turned) = (foot, false);
    let mut lay = |yard: &mut Yard, half: i16, high: i16, parts: i16, form: Form| {
        for i in 0..parts {
            let along = [i, i + 1].map(|i| middle - half + 2 * half / parts * i);
            let across = [middle - half, middle + half];
            let [x, y] = if turned {
                [across, along]
            } else {
                [along, across]
            };
            let seat = Seat::new([x[0], y[0], z], [x[1] - x[0], y[1] - y[0], high], what);
            yard.fit(seat.form(form), &there);
        }
        z += high;
        turned = !turned;
    };
    let half = wide / 2;
    lay(yard, half, 200, 1, Form::Block);
    let shaft = half - half / 8;
    for _ in 0..LAYERS {
        lay(yard, shaft, HIGH / LAYERS, 2, Form::Block);
    }
    lay(yard, half - half / 20, 90, 1, Form::Block);
    lay(yard, half + half / 12, 130, 1, Form::Block);
    lay(yard, half - half / 20, half * 2 / 3, 1, Form::Spire(0.12));
}
