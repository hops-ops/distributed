//! What whoever lives there has.
use super::*;
use crate::masonry::{
    furniture::{BUTT, CASK, JUG, MUG},
    house::chimney::BOWL,
    BARK,
};
use std::f32::consts::FRAC_PI_2;
use Material::{Ceramic, Glasswool, Oak};

pub fn goods(plan: &mut Plan) {
    let mm = |v: i16| v * 70;
    let floor = mm(FLOOR);
    let [right, back] = [LONG - THICK, DEEP - THICK].map(mm);
    let near = mm(THICK);

    let bed = plan.spot(0, [right - 1010, back - 530, floor], 0.);
    plan.box_bed(bed, [1900, 960, 1960]);
    let shelves = plan.spot(0, [near + 1290, back - 205, floor], 0.);
    plan.shelves(shelves, [1150, 300, 1780]);

    // A table below the window at the front.
    let table = plan.spot(0, [4560, near + 480, floor], 0.03);
    plan.table(table, [1500, 760, 740], [80, 3], (Oak, 0));
    for (x, y, size, form) in [
        (-420, 60, [190, 250], JUG),
        (-190, -120, [92, 100], MUG),
        (60, 40, [270, 95], BOWL),
        (420, -60, [92, 100], MUG),
    ] {
        plan.turned(table, [x, y, 740], size, Ceramic, form);
    }
    let bench = plan.spot(0, [4520, near + 1080, floor], -0.05);
    plan.bench(bench, [1450, 260, 440]);
    // Two sit by the fire, clear of the way in from the door.
    for (at, turn) in [
        ([3560, near + 560], 0.4),
        ([1190, 3000], 1.3),
        ([1200, 1400], 0.2),
    ] {
        let stool = plan.spot(0, [at[0], at[1], floor], turn);
        plan.stool(stool, 450, (Oak, 0));
    }
    let bench = plan.spot(0, [3080, back - 170, floor], 0.02);
    plan.bench(bench, [1250, 270, 430]);
    let rug = plan.spot(0, [2750, 2350, floor], 0.);
    for i in 0..9 {
        let at = [-450 + i * 100, -600, 0];
        let strip = Seat::new(at, [100, 1200, 12], Glasswool);
        let paint = [1, 2, 3, 2][i as usize % 4];
        plan.seats.push(strip.paint(paint).on(rug));
    }

    // Beside the chimney: firewood on one side, meal and water on the other.
    let wood = plan.spot(0, [near + 245, 3530, floor], 0.);
    plan.logs(wood, [430, 104], &[7, 6, 7, 6, 5, 4], BARK);
    let cask = plan.spot(0, [near + 290, near + 560, floor], 0.);
    plan.cask(cask, [480, 700], &CASK);
    plan.turned(cask, [40, 30, 660], [210, 150], Ceramic, BOWL);

    let hook = plan.spot(0, [2660, 2080, mm(LEVELS[4] + 2)], 0.3);
    plan.lantern(hook, 260);

    // Under the eaves: more wood on two poles, and a butt.
    let window = mm(62);
    for y in [-370, -150] {
        let pole = Seat::new([window - 560, y, 0], [1120, 80, 70], Oak);
        plan.seats.push(pole);
    }
    let pile = plan.spot(0, [window, -230, 70], FRAC_PI_2);
    plan.logs(pile, [400, 110], &[10, 9, 10, 9, 10, 9, 6], BARK);
    for x in [6, 10] {
        let foot = Seat::rough([x - 3, -6, 0], [4, 6, 4], Material::Granite);
        plan.seats.push(foot);
    }
    let butt = plan.spot(0, [mm(7), -215, mm(4)], 0.);
    plan.cask(butt, [410, 760], &BUTT);
}
