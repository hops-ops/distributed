//! What the people who live there have put down.
use super::{
    rooms::{COUNTER, FACE, RANGE, RANGE_BAR, SINK, SLAB},
    *,
};
use crate::masonry::material::{BRASS, CHROME, COPPER};
use goods::*;
use Material::{Paper, Tin};

/// On the counter, on the range, on the island, and at the bar of the oven.
pub fn kitchen(plan: &mut Plan, walls: &[Wall; 4], inner: &Wall, window: &Opening) {
    let [front, right, back, _] = walls;
    const TOP: i16 = COUNTER + SLAB;
    let on = |a: i16, d: i16, turn: i16| right.spot([a, FACE + d, TOP], turn);
    tap(plan, on(SINK, 42, 0));
    bottle(plan, on(SINK + 190, 70, 0), [62, 190], OIL);
    kettle(plan, on(RANGE[0] + 200, 230, 35), CHROME);
    pot(plan, on(RANGE[1] - 190, 400, 0), [230, 130], (Tin, COPPER));
    spoons(plan, on(RANGE[0] - 110, 150, 0), CREAM);
    bottle(plan, on(RANGE[0] - 235, 110, 0), [68, 290], OIL);
    bottle(plan, on(RANGE[0] - 325, 140, 20), [76, 315], WINE);
    for (a, size, full, what) in [
        (-480, [130, 230], 0.9, PASTA),
        (-630, [115, 180], 0.6, FLOUR),
        (-780, [100, 140], 0.8, LENTILS),
    ] {
        jar(plan, on(RANGE[0] + a, 130, 0), size, full, what);
    }
    for (a, d, turn, glaze) in [
        (5010, 190, 40, COBALT),
        (5130, 130, -70, STONE),
        (5140, 270, 15, CREAM),
    ] {
        mug(plan, on(a, d, turn), glaze, false);
    }
    plates(plan, on(5390, 210, 0), 250, STONE);
    herb(plan, on(5650, 200, 0), 130, CLAY);
    let bar = LEVEL + RANGE_BAR + 20;
    let at = [RANGE[0] + 230, FACE + 663, bar];
    hung(plan, right.spot(at, 0), 330, [260, 380], 20, TOWEL);

    let island = &rooms::middle(right);
    let on = |a: i16, d: i16, turn: i16| island.spot([a, FACE + d, TOP], turn);
    fruits(plan, on(960, 300, 0), STONE);
    let (spot, thick) = (on(420, 330, 8), 24);
    Thing::new(plan, spot).block([-210, -140, 0], [420, 280, thick], Pine, CARVED);
    let ([x, y, z], turn) = spot;
    loaf(plan, ([x, y, z + thick], turn + 14));
    mug(plan, on(130, 480, 120), COBALT, true);
    for (d, turn) in [(120, 20), (530, -8)] {
        // At its end, where nobody has to get past.
        let ([x, y, _], turn) = on(1640, d, turn);
        let at = stand(plan, ([x, y, LEVEL], turn));
        plan.stool(at, 640, (Pine, FLOOR));
    }
    clock(plan, front.spot([5830, FACE, LEVEL + 1850], 0));
    for a in [3300, 3820, 4340] {
        // On the far side of that wall.
        let at = inner.spot([a, -THIN, LEVEL + 1600], 180);
        picture(plan, at, [400, 520], FLOOR, PRINT);
    }
    picture(
        plan,
        back.spot([3230, FACE, LEVEL + 1580], 0),
        [430, 560],
        STAIN,
        PRINT,
    );
    let sill = window.up[0] + joinery::SILL;
    for (a, wide, glaze) in [(-420, 88, CLAY), (-250, 74, CREAM), (440, 92, STONE)] {
        herb(
            plan,
            right.spot([SINK + a, FACE + 28, sill], 0),
            wide,
            glaze,
        );
    }
    let mat = right.seat([3560, 880, LEVEL], [1700, 600, 12], Material::Glasswool);
    plan.seats.push(mat.paint(KILIM));
    bin(plan, front.spot([5560, FACE + 190, LEVEL], 0));
}

/// A bent tap over the sink, and a lever at each side.
fn tap(plan: &mut Plan, spot: Spot) {
    let mut on = Thing::new(plan, spot);
    let (chrome, bar) = ((Material::Iron, CHROME), &[[0., 1.], [1., 1.]]);
    on.round(bar, 38, [0, 12], chrome.0, chrome.1);
    on.round(bar, 24, [12, 235], chrome.0, chrome.1);
    bow(&mut on.leaning(0., [77, 232], 0.), [22, 176], chrome);
    let mut end = on.leaning(0., [154, 196], 0.);
    end.round(bar, 24, [0, 40], chrome.0, chrome.1);
    for a in [-105, 105] {
        on.block([a - 14, -14, 0], [28, 28, 44], chrome.0, chrome.1);
        on.block([a - 7, -14, 44], [14, 75, 9], chrome.0, chrome.1);
    }
}

/// On the tables, around the sofa and at the stove.
pub fn living(plan: &mut Plan, [front, _, back, _]: &[Wall; 4], inner: &Wall) {
    let on = |[a, d]: [i16; 2], z: i16| {
        move |x: i16, y: i16, turn: i16| front.spot([a + x, d + y, LEVEL + z], turn)
    };
    let table = on([700, 1050], 745);
    flowers(plan, table(800, 430, 0), GREEN);
    newspaper(plan, table(1250, 270, -12));
    mug(plan, table(1010, 190, 150), CREAM, true);
    plate(plan, table(420, 620, 0), 260, STONE);
    mug(plan, table(610, 700, 60), COBALT, false);

    const LOW: [i16; 3] = [900, 440, 400];
    let floor = on([0, 0], 0);
    let at = stand(plan, floor(3300, 4560, 0));
    plan.table(at, LOW, [42, 1], (Pine, FLOOR));
    let low = on([3300, 4560], LOW[2]);
    pile(plan, low(-240, 20, 12), 3);
    mug(plan, low(60, -90, 40), STONE, true);
    newspaper(plan, low(250, 10, 78));
    blades(plan, floor(2060, 5640, 0), [310, 290], STONE);
    billets(plan, floor(4290, chimney::HEARTH[1] + 330, 90), 5);
    for d in chimney::HEARTH.map(|d| d + if d < 3364 { 315 } else { 85 }) {
        let mut on = Thing::new(plan, floor(3215, d, 3));
        let (at, size) = ([-190, -190, 452], [380, 380, 48]);
        on.block(at, size, Material::Glasswool, WOVEN[1]);
    }
    for (a, z, size, frame) in [
        (2340, 1600, [420, 540], FLOOR),
        (2805, 1660, [330, 420], STAIN),
    ] {
        let at = inner.spot([a, FOUR + THIN, LEVEL + z], 0);
        picture(plan, at, size, frame, PRINT);
    }
    // Over an arm of the sofa.
    let arm = back.spot([LONG - 3300 + 855, FACE + 560, LEVEL + 620], 90);
    hung(plan, arm, 460, [330, 260], 190, PLAID);
}

/// In the corner that is not done somebody is at work, on a sheet that keeps the
/// floor clean.
pub fn work(plan: &mut Plan, front: &Wall) {
    const DEEP_IN: i16 = DEEP - FACE - 1400;
    const SHEET: i16 = 12;
    let on = |a: i16, d: i16, turn: i16| front.spot([FACE + a, DEEP_IN + d, LEVEL + SHEET], turn);
    let at = [FACE + 40, DEEP_IN, LEVEL];
    let sheet = front.seat(at, [1230, 1360, SHEET], Material::Glasswool);
    plan.seats.push(sheet.paint(CANVAS));
    ladder(plan, on(560, 830, 160), 1500);
    bucket(plan, on(1060, 420, 35));
    drill(plan, on(1000, 130, 60));
    carton(plan, on(790, 110, -20), [150, 95, 64], 1);
    let studs = [FACE + 1300 + 50, DEEP - FACE - 1900, LEVEL + 2 * TWO];
    hammer(plan, front.spot(studs, 84));
}

/// Books on the shelves, some of them aslant where one was taken out.
pub fn books(plan: &mut Plan, key: u32, inner: &Wall) {
    let mut rolls = 0;
    let mut roll = |from: i16, to: i16| {
        rolls += 1;
        from + (super::super::roll(key, rolls) * f32::from(to + 1 - from)) as i16
    };
    let [a, d] = rooms::SHELVES;
    for z in &rooms::LEVELS[1..5] {
        let mut x = 27 + roll(0, 40);
        let end = roll(520, 940);
        while x < end {
            let [thick, deep, tall] = [roll(20, 52), roll(140, 205), roll(190, 285)];
            if x + thick > 970 {
                break;
            }
            let at = [a + x + thick / 2, d + 240 - deep / 2, LEVEL + z + 25];
            let mut on = Thing::new(plan, inner.spot(at, 0));
            on.block([-thick / 2, -deep / 2, 0], [thick, deep, tall], Paper, BOOK);
            x += thick + 1;
        }
    }
}

/// A knob on the front door, a coat on its hook, boots, and a mat.
pub fn entrance(plan: &mut Plan, front: &Wall, door: &Opening) {
    let hinge = door.along[0] + 19 - 22;
    for (a, turn) in [(hinge - 22, 90), (hinge + 22, -90)] {
        let at = [a, FACE + CASING + 945, LEVEL + 960];
        knob(plan, front.spot(at, turn), 58, BRASS);
    }
    let (from, up) = (4310, LEVEL + 1640);
    let mut on = Thing::new(plan, front.spot([from, FACE, up], 0));
    on.block([0, 0, 0], [540, 20, 90], Pine, STAIN);
    for i in 0..3 {
        let a = 90 + 180 * i;
        on.block([a - 6, 20, 30], [12, 55, 12], Material::Iron, BRASS);
        on.block([a - 6, 63, 42], [12, 12, 22], Material::Iron, BRASS);
    }
    coat(plan, front.spot([from + 270, FACE + 22, up], 0), WAXED);
    let at = [door.along[0] - 420, FACE, LEVEL + 1520];
    picture(plan, front.spot(at, 0), [480, 620], FLOOR, PRINT);
    boots(plan, front.spot([4420, FACE + 190, LEVEL], 8));
    let mut on = Thing::new(plan, front.spot([3480, FACE + 330, LEVEL], 2));
    on.block([-380, -230, 0], [760, 460, 14], Material::Glasswool, JUTE);
}
