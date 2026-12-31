//! An obelisk of blocks on a pedestal, with steps around it.
use super::*;
use Material::Sandstone;

/// How high a step is (mm), and how far each is in from the one below.
const STEP: i16 = 170;
const TREAD: i16 = 260;

pub fn obelisk(yard: &mut Yard, village: Village) {
    let side = village.size[0] * MM;
    let count = if side > 2100 { 3 } else { 2 };
    let mut z = steps(yard, side, count, [TREAD, STEP], GRASS, Sandstone);
    // The pedestal: a foot, the block with nothing on it, and a slab.
    let wide = side - 2 * count * TREAD;
    let mut put = |half: i16, high: i16, form: Form| {
        let lo = [side / 2 - half, side / 2 - half, z];
        let hi = [side / 2 + half, side / 2 + half, z + high];
        yard.put(0, [lo, hi], Sandstone).form = form;
        z += high;
    };
    let half = wide / 2;
    put(half, 150, Form::Block);
    put(half - 60, half * 3 / 2, Form::Block);
    put(half + 20, 130, Form::Block);
    // It is as slim as those of the Egyptians: ten times as high as it is wide.
    let foot = half * 2 / 3;
    let n = 5 + i16::from(side > 2100);
    let thin = |i: i16| f32::from(foot) * (1. - 0.32 * f32::from(i) / f32::from(n));
    for i in 0..n {
        let low = thin(i).round() as i16;
        let top = thin(i + 1).round() / f32::from(low);
        put(low, foot * 18 / n, Form::Spire(top));
    }
    let low = thin(n).round() as i16;
    put(low, low * 7 / 4, Form::Spire(0.06));
}

/// Steps so deep and so high around a square. Every one stands on the ground, around the
/// next one. How high the uppermost is.
pub fn steps(
    yard: &mut Yard,
    side: i16,
    count: i16,
    [tread, step]: [i16; 2],
    grass: i16,
    what: Material,
) -> i16 {
    let mut z = grass;
    for i in 0..count {
        z += step;
        let [a, b] = [i * tread, (i + 1) * tread];
        for (x, y) in [
            ([a, side - a], [a, b]),
            ([a, side - a], [side - b, side - a]),
            ([a, b], [b, side - b]),
            ([side - b, side - a], [b, side - b]),
        ] {
            slabs(yard, x, y, z, what);
        }
    }
    let within = [count * tread, side - count * tread];
    slabs(yard, within, [within[0], side / 2], z, what);
    slabs(yard, within, [side / 2, within[1]], z, what);
    z
}

/// Blocks from the ground up along the longer side of a rectangle.
fn slabs(yard: &mut Yard, x: Span, y: Span, top: i16, what: Material) {
    let turned = y[1] - y[0] > x[1] - x[0];
    let (long, wide) = if turned { (y, x) } else { (x, y) };
    for ends in yard.lengths(long, [520, 900], &[], 0).windows(2) {
        let ends = [ends[0], ends[1]];
        let [x, y] = if turned { [wide, ends] } else { [ends, wide] };
        yard.put(0, [[x[0], y[0], 0], [x[1], y[1], top]], what);
    }
}
