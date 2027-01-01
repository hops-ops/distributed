//! What the people who live there have put down.
use super::{
    rooms::{COUNTER, FACE, RANGE_BAR, SLAB},
    *,
};
use crate::masonry::material::{BRASS, CHROME, COPPER};
use goods::*;
use Material::{Paper, Tin};

/// On the counter, on the range, on the island, and at the bar of the oven.
pub fn kitchen(plan: &mut Plan, house: &House, walls: &[Wall; 4], window: &Opening) {
    let [front, right, back, _] = walls;
    let (inner, sink, range) = (&house.before_kitchen(), house.sink(), house.range());
    const TOP: i16 = COUNTER + SLAB;
    let on = |a: i16, d: i16, turn: i16| right.spot([a, FACE + d, TOP], turn);
    tap(plan, on(sink, 42, 0));
    bottle(plan, on(sink + 190, 70, 0), [62, 190], OIL);
    kettle(plan, on(range[0] + 200, 230, 35), CHROME);
    pot(plan, on(range[1] - 190, 400, 0), [230, 130], (Tin, COPPER));
    spoons(plan, on(range[0] - 110, 150, 0), CREAM);
    bottle(plan, on(range[0] - 235, 110, 0), [68, 290], OIL);
    bottle(plan, on(range[0] - 325, 140, 20), [76, 315], WINE);
    for (a, size, full, what) in [
        (-480, [130, 230], 0.9, PASTA),
        (-630, [115, 180], 0.6, FLOUR),
        (-780, [100, 140], 0.8, LENTILS),
    ] {
        jar(plan, on(range[0] + a, 130, 0), size, full, what);
    }
    for (a, d, turn, glaze) in [
        (712, 190, 40, COBALT),
        (832, 130, -70, STONE),
        (842, 270, 15, CREAM),
    ] {
        mug(plan, on(sink + a, d, turn), glaze, false);
    }
    plates(plan, on(sink + 1092, 210, 0), 250, STONE);
    herb(plan, on(sink + 1352, 200, 0), 130, CLAY);
    let bar = LEVEL + RANGE_BAR + 20;
    let at = [range[0] + 230, FACE + 663, bar];
    hung(plan, right.spot(at, 0), 330, [260, 380], 20, TOWEL);

    if house.dines {
        laid(plan, &house.nook(), [0, 0]);
    } else {
        island(plan, &rooms::middle(house, right));
    }
    clock(plan, front.spot([house.inner + 871, FACE, LEVEL + 1850], 0));
    for a in [250, 770, 1290] {
        // On the far side of that wall, where the way through it is not.
        let a = house.deep / 2 + if house.behind { 240 - a } else { a };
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
            right.spot([sink + a, FACE + 28, sill], 0),
            wide,
            glaze,
        );
    }
    let mat = right.seat(
        [sink - 738, 880, LEVEL],
        [1700, 600, 12],
        Material::Glasswool,
    );
    plan.seats.push(mat.paint(KILIM));
    bin(plan, front.spot([house.inner + 601, FACE + 190, LEVEL], 0));
}

/// Fruit, a loaf on its board, and two stools at the end, where nobody has to get past.
fn island(plan: &mut Plan, island: &Wall) {
    const TOP: i16 = COUNTER + SLAB;
    let on = |a: i16, d: i16, turn: i16| island.spot([a, FACE + d, TOP], turn);
    fruits(plan, on(960, 300, 0), STONE);
    let (spot, thick) = (on(420, 330, 8), 24);
    Thing::new(plan, spot).block([-210, -140, 0], [420, 280, thick], Pine, CARVED);
    let ([x, y, z], turn) = spot;
    loaf(plan, ([x, y, z + thick], turn + 14));
    mug(plan, on(130, 480, 120), COBALT, true);
    for (d, turn) in [(120, 20), (530, -8)] {
        let ([x, y, _], turn) = on(1640, d, turn);
        let at = stand(plan, ([x, y, LEVEL], turn));
        plan.stool(at, 640, (Pine, FLOOR));
    }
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

/// Flowers, a newspaper and a late breakfast on a table that begins here along a wall.
fn laid(plan: &mut Plan, wall: &Wall, [a, d]: [i16; 2]) {
    let on = |x: i16, y: i16, turn: i16| wall.spot([a + x, d + y, LEVEL + 745], turn);
    flowers(plan, on(800, 430, 0), GREEN);
    newspaper(plan, on(1250, 270, -12));
    mug(plan, on(1010, 190, 150), CREAM, true);
    plate(plan, on(420, 620, 0), 260, STONE);
    mug(plan, on(610, 700, 60), COBALT, false);
}

/// On the tables, around the sofa and at the stove.
pub fn living(plan: &mut Plan, house: &House, [front, _, back, left]: &[Wall; 4]) {
    let (inner, hearth) = (&house.before_kitchen(), chimney::hearth(house));
    let on = |[a, d]: [i16; 2], z: i16| {
        move |x: i16, y: i16, turn: i16| front.spot([a + x, d + y, LEVEL + z], turn)
    };
    if house.lift() > 0 {
        // Nothing is in the way to the stairs.
    } else if house.dines {
        // A chair to read in under the window at the left, or beside the way from there.
        let mut wall = *left;
        wall.corner[0] += house.wing;
        let from_front = if house.wing > 0 { 1400 } else { 1900 };
        reading(plan, house, &wall, house.deep - from_front);
    } else {
        laid(plan, front, house.table());
    }

    const LOW: [i16; 3] = [900, 440, 400];
    let floor = on([0, 0], 0);
    let middle = [house.inner - 1659, house.deep - 1540];
    let at = stand(plan, on(middle, 0)(0, 0, 0));
    plan.table(at, LOW, [42, 1], (Pine, FLOOR));
    let low = on(middle, LOW[2]);
    pile(plan, low(-240, 20, 12), 3);
    mug(plan, low(60, -90, 40), STONE, true);
    newspaper(plan, low(250, 10, 78));
    let [x, y] = [house.inner - 2899, house.deep - 460];
    blades(plan, floor(x, y, 0), [310, 290], STONE);
    // Where nobody passes on the way into the kitchen.
    let y = if house.behind {
        hearth[0] - 330
    } else {
        hearth[1] + 330
    };
    billets(plan, floor(house.inner - 669, y, 90), 5);
    for d in [hearth[0] + 315, hearth[1] + 85] {
        let mut on = Thing::new(plan, floor(house.inner - 1744, d, 3));
        let (at, size) = ([-190, -190, 452], [380, 380, 48]);
        on.block(at, size, Material::Glasswool, house.cloth[1]);
    }
    for (a, z, size, frame) in [
        (-710, 1600, [420, 540], FLOOR),
        (-245, 1660, [330, 420], STAIN),
    ] {
        let at = [house.deep / 2 + a, FOUR + THIN, LEVEL + z];
        picture(plan, inner.spot(at, 0), size, frame, PRINT);
    }
    // Over an arm of the sofa.
    let arm = house.long - house.inner + 1659 + 855;
    let arm = back.spot([arm, FACE + 560, LEVEL + 620], 90);
    hung(plan, arm, 460, [330, 260], 190, PLAID);
}

/// An armchair with its back to a wall, a small table with a lamp, and a rug.
pub fn reading(plan: &mut Plan, house: &House, wall: &Wall, middle: i16) {
    plan.seats.extend(rooms::sofa(wall, middle, 1, house.cloth));
    let at = |a: i16, d: i16, z: i16| wall.spot([middle + a, FACE + d, LEVEL + z], 0);
    round_table(plan, at(870, 420, 0), [480, 560]);
    lamp(plan, at(930, 360, 560), CREAM);
    pile(plan, at(780, 490, 560), 2);
    let rug = wall.seat(
        [middle - 700, FACE + 960, LEVEL],
        [1400, 900, 12],
        Material::Glasswool,
    );
    plan.seats.push(rug.paint(KILIM));
}

/// What is in the far corner of the living room.
pub fn corner(plan: &mut Plan, house: &House, [front, _, back, _]: &[Wall; 4]) {
    // Along the back wall one comes from the right.
    let at = |a: i16, d: i16, z: i16| [house.long - house.wing - FACE - a, FACE + d, LEVEL + z];
    match house.corner {
        Corner::Work => work(plan, house, front),
        Corner::Bed => {
            bed(plan, back.spot(at(600, 24, 0), 0), QUILT);
            let beside = back.spot(at(1360, 260, 0), 0);
            round_table(plan, beside, [400, 520]);
            lamp(plan, back.spot(at(1360, 260, 520), 0), STONE);
        }
        Corner::Desk => {
            desk(plan, back, house.long - house.wing - FACE);
            picture(
                plan,
                back.spot(at(720, 0, 1560), 0),
                [620, 460],
                FLOOR,
                PRINT,
            );
        }
        Corner::Stairs => {}
    }
}

/// A table for letters along a wall, that ends just before this, and a stool.
fn desk(plan: &mut Plan, wall: &Wall, end: i16) {
    let at = |a: i16, d: i16, z: i16| [end - a, FACE + d, LEVEL + z];
    let desk = stand(plan, wall.spot(at(720, 350, 0), 0));
    plan.table(desk, [1300, 620, 740], [54, 3], (Pine, STAIN));
    let chair = stand(plan, wall.spot(at(700, 860, 0), 25));
    plan.stool(chair, 440, (Pine, STAIN));
    let on = |a: i16, d: i16, turn: i16| wall.spot(at(a, d, 740), turn);
    lamp(plan, on(230, 240, 0), GREEN);
    pile(plan, on(1160, 250, 15), 4);
    newspaper(plan, on(700, 370, 184));
    mug(plan, on(980, 470, 60), COBALT, true);
}

/// What is in a room before the front, that goes from here to there along it: a desk below its
/// large window, shelves, a rug, and a picture beside the way in.
pub fn study(plan: &mut Plan, key: u32, [from, to]: [i16; 2], front: &Wall) {
    let [x, y] = FROM;
    let [street, right, ..] = &Wall::around([[x + from, y - ell::DEEP], [x + to, y]], SIX);
    desk(plan, street, street.long / 2 + 800);
    // What is on another lattice than the skirting would lean on it if it stood closer.
    let (middle, d) = (ell::DEEP - 640, FACE + CASING + 10);
    plan.seats.extend(rooms::shelves(right, [middle, d]));
    books(plan, key ^ 1, right, [middle, d]);
    let rug = street.seat(
        [street.long / 2 - 700, FACE + 1060, LEVEL],
        [1400, 900, 12],
        Material::Glasswool,
    );
    plan.seats.push(rug.paint(KILIM));
    let beside = front.spot([from + 2200, -THIN, LEVEL + 1560], 180);
    picture(plan, beside, [620, 460], FLOOR, PRINT);
}

/// A wide bed with its head at a wall, and a table at each side.
pub fn for_two(plan: &mut Plan, wall: &Wall, middle: i16) {
    let at = |a: i16, d: i16, z: i16, turn: i16| wall.spot([middle + a, FACE + d, LEVEL + z], turn);
    wide_bed(plan, at(0, 24, 0, 0), 1440, QUILT);
    for (a, glaze) in [(-1060, CREAM), (1060, COBALT)] {
        round_table(plan, at(a, 260, 0, 0), [420, 540]);
        lamp(plan, at(a, 260, 540, 0), glaze);
    }
    picture(plan, at(0, 0, 1640, 0), [760, 520], FLOOR, PRINT);
}

/// Such a bed, a rug, and a cupboard for clothes.
pub fn bedroom(plan: &mut Plan, house: &House, [front, _, back, _]: &[Wall; 4]) {
    for_two(plan, back, house.long - design::BEDROOM);
    let rug = front.seat(
        [design::BEDROOM - 1100, 2300, LEVEL],
        [2200, 1300, 12],
        Material::Glasswool,
    );
    plan.seats.push(rug.paint(KILIM));
    rooms::wardrobe(plan, front, rooms::WARDROBE, house.units[1]);
}

/// Somebody is at work there, on a sheet that keeps the floor clean.
fn work(plan: &mut Plan, house: &House, front: &Wall) {
    const SHEET: i16 = 12;
    let deep = house.deep - FACE - 1400;
    let on = |a: i16, d: i16, turn: i16| front.spot([FACE + a, deep + d, LEVEL + SHEET], turn);
    let at = [FACE + 40, deep, LEVEL];
    let sheet = front.seat(at, [1230, 1360, SHEET], Material::Glasswool);
    plan.seats.push(sheet.paint(CANVAS));
    ladder(plan, on(560, 830, 160), 1500);
    bucket(plan, on(1060, 420, 35));
    drill(plan, on(1000, 130, 60));
    carton(plan, on(790, 110, -20), [150, 95, 64], 1);
    let studs = [FACE + 1300 + 50, house.deep - FACE - 1900, LEVEL + 2 * TWO];
    hammer(plan, front.spot(studs, 84));
}

/// Books on shelves with their middle so far along a wall, and so far from it.
pub fn books(plan: &mut Plan, key: u32, wall: &Wall, [middle, d]: [i16; 2]) {
    let mut rolls = 0;
    let mut roll = |from: i16, to: i16| {
        rolls += 1;
        from + (super::super::roll(key, rolls) * f32::from(to + 1 - from)) as i16
    };
    let a = middle - 500;
    for z in &rooms::LEVELS[1..5] {
        let mut x = 27 + roll(0, 40);
        let end = roll(520, 940);
        while x < end {
            let [thick, deep, tall] = [roll(20, 52), roll(140, 205), roll(190, 285)];
            if x + thick > 970 {
                break;
            }
            let at = [a + x + thick / 2, d + 240 - deep / 2, LEVEL + z + 25];
            let mut on = Thing::new(plan, wall.spot(at, 0));
            on.block([-thick / 2, -deep / 2, 0], [thick, deep, tall], Paper, BOOK);
            x += thick + 1;
        }
    }
}

/// A knob on the front door, a coat on its hook, boots, and a mat.
pub fn entrance(plan: &mut Plan, house: &House, front: &Wall, door: &Opening) {
    let hinge = door.along[0] + 19 - 22;
    for (a, turn) in [(hinge - 22, 90), (hinge + 22, -90)] {
        let at = [a, FACE + CASING + 945, LEVEL + 960];
        knob(plan, front.spot(at, turn), 58, BRASS);
    }
    let (from, up) = (house.inner - 649, LEVEL + 1640);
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
    boots(plan, front.spot([house.inner - 539, FACE + 190, LEVEL], 8));
    let mut on = Thing::new(plan, front.spot([house.inner - 1479, FACE + 330, LEVEL], 2));
    on.block([-380, -230, 0], [760, 460, 14], Material::Glasswool, JUTE);
}
