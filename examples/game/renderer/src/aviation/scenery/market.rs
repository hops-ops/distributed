//! The last leg of the trip on foot. The glass arrivals hall faces south
//! over the marked walkway. All twenty-five blocks behind it use the same
//! turns, shop widths and roof lines as Coppercross on the Mob Pit grid.
use super::*;
use game_sim::mobpit::city::Trade;

const WINDOW: Paint = Paint(0x446574, 33.);
const SIGN: Paint = Paint(0xffe1a1, 34.);
const STONE: Paint = Paint(0xa49e8c, 31.);
const FASCIA: Paint = Paint(0x143841, 6.);

fn terminal(m: &mut Surface) {
    let [x, y] = west::TERMINAL.center.map(f64::from);
    let origin = v(x, west::DECK.into(), -y);
    let at = |x, y, z| origin + v(x, y, z);
    let roof = Paint(0x4d5a5f, 30.);
    // Elevated ribbon of windows with breeze fins, deep projecting eaves
    // and concrete end walls. The clear span keeps the walk to the gate free.
    m.block(at(0., 3.85, 0.), v(43.6, 7.7, 17.84), WINDOW);
    m.block(at(0., 0.30, 0.), v(43.8, 0.60, 18.), STONE);
    m.block(at(0., 7.81, 0.), v(45., 0.34, 20.3), FASCIA);
    m.block(at(0., 8.13, 0.), v(45., 0.30, 20.3), roof);
    m.block(at(0., 3.65, 0.), v(44.4, 0.38, 18.58), STONE);
    for i in -10_i32..=10 {
        let x = i as f64 * 2.;
        for end in [-1., 1.] {
            m.block(at(x, 5.72, end * 9.03), v(0.13, 3.82, 0.42), ALLOY);
            if i.abs() >= 2 || end < 0. {
                m.block(at(x, 1.85, end * 8.96), v(0.105, 3.36, 0.16), FASCIA);
            }
        }
    }
    for side in [-1., 1.] {
        m.block(at(side * 21.5, 3.85, 0.), v(1., 7.7, 18.15), STONE);
        m.block(at(side * 19.7, 3.85, 8.99), v(1.76, 7.7, 0.34), STONE);
        m.block(at(side * 18.77, 3.87, 9.21), v(0.23, 7.6, 0.12), STRIPE);
        m.block(at(side * 10.4, 1.07, 9.12), v(16.2, 0.12, 0.13), ALLOY);
        m.block(at(side * 14., 8.38, -3.), v(4.2, 0.47, 2.8), GRILLE);
        m.block(at(side * 14., 8.64, -3.), v(4.4, 0.09, 2.96), DARK);
    }
    m.block(at(0., 5.81, 9.41), v(19., 2.27, 0.28), FASCIA);
    m.stencil("COPPERCROSS", at(0., 5.78, 9.57), V::X, V::Y, 1.52, SIGN);
    m.block(at(0., 3.74, 10.66), v(15.7, 0.38, 4.7), FASCIA);
    m.block(at(0., 3.95, 10.78), v(15.9, 0.117, 4.68), STRIPE);
    m.block(at(0., 3.53, 12.63), v(14.8, 0.07, 0.08), SIGN);
    // Pair of glazed entrance doors with brushed kick plates, pulls,
    // contrast strips and a backlit wayfinding sign.
    m.block(at(0., 1.45, 9.11), v(4.17, 2.91, 0.25), SEAL);
    for side in [-1., 1.] {
        let x = side * 0.976;
        m.block(at(x, 1.38, 9.25), v(1.87, 2.68, 0.12), WINDOW);
        m.block(at(x, 0.19, 9.32), v(1.87, 0.35, 0.03), ALLOY);
        m.block(at(x, 1.32, 9.32), v(1.87, 0.08, 0.03), SIGN);
        m.line(
            &[
                at(0.20 * side, 0.79, 9.33),
                at(0.20 * side, 0.79, 9.5),
                at(0.20 * side, 1.61, 9.5),
                at(0.20 * side, 1.61, 9.33),
            ],
            0.033,
            ALLOY,
        );
        for rib in 0..=2 {
            let top = at(side * (3.64 + 1.87 * f64::from(rib)), 3.53, 12.29);
            let anchor = top + v(-0.64 * side, -0.91, -3.34);
            m.block(anchor, v(0.23, 0.34, 0.14), FASCIA);
            m.pipe(top + V::Y * 0.056, anchor, 0.048, ALLOY);
        }
    }
    m.block(at(0., 3.06, 9.32), v(4.45, 0.77, 0.21), FASCIA);
    m.stencil("MARKET", at(0., 3.07, 9.44), V::X, V::Y, 0.43, SIGN);
    m.block(at(0., 0.021, 10.), v(4.1, 0.042, 1.74), RUBBER);
    m.block(at(0., 0.044, 10.64), v(4.1, 0.012, 0.09), CAUTION);
}

fn shop(m: &mut Surface, lot: &west::Lot) {
    let b = lot.building;
    let [x, y] = lot.shell.center.map(f64::from);
    let base = v(x, west::DECK.into(), -y);
    let [w, d] = [f64::from(b.width), f64::from(b.depth)];
    let h = f64::from(b.roof());
    let (right, front) = match b.turn {
        0 => (V::X, V::Z),
        1 => (-V::Z, V::X),
        2 => (-V::X, -V::Z),
        _ => (V::Z, -V::X),
    };
    let stone = Paint(
        [0xa98f7c, 0xd4b68c, 0xcbbca0, 0xa57257, 0x9b695c, 0xb29274][(b.key % 6) as usize],
        29.,
    );
    let copper = Paint(0x44746e, 6.);
    let canopy = match b.trade {
        Trade::Hall => copper,
        Trade::Books => Paint(0x923f2c, 6.),
        Trade::Cloth => Paint(0xb07734, 6.),
        Trade::Inn => Paint(0x203e51, 6.),
    };
    // One quad per wall. Its UVs count real window bays and floors. WGSL
    // creates the glazing, sills, reveals, blinds and brick courses.
    for (n, u, width, offset) in [
        (front, right, w, d),
        (-front, -right, w, d),
        (right, -front, d, w),
        (-right, front, d, w),
    ] {
        let bays = (width * 0.87).round() as f32;
        let half = bays * 0.5;
        let point = |a: f64, y: f64| base + n * offset + u * (a * width) + V::Y * y;
        let id = m.point(point(-1., 0.), n, stone, [-half, 0.]);
        m.point(point(1., 0.), n, stone, [half, 0.]);
        m.point(point(1., h), n, stone, [half, h as f32]);
        m.point(point(-1., h), n, stone, [-half, h as f32]);
        m.join([id, id + 1, id + 2, id + 3], false);
    }
    let [a, c] = lot.shell.half.map(f64::from);
    let roof = if b.trade == Trade::Hall {
        copper
    } else {
        Paint(0x535a5d, 30.)
    };
    m.block(
        base + V::Y * (h - 0.03),
        v(a * 2. + 0.44, 0.28, c * 2. + 0.44),
        STONE,
    );
    m.block(base + V::Y * (h + 0.17), v(a * 2., 0.21, c * 2.), roof);
    let at = base + right * (w * 0.47) - front * d * 0.54 + V::Y * (h + 0.35);
    m.block(at, v(1.4, 0.19, 1.07), DARK);
    m.block(at + V::Y * 0.09, v(1.19, 0.07, 0.92), GRILLE);
    let band = base + front * (d + 0.41) + V::Y * 2.79;
    m.oriented(
        band,
        [right * (w * 1.78), V::Y * 0.27, front * 0.91],
        canopy,
    );
    let sign = base + front * (d + 0.17) + V::Y * 1.31;
    m.oriented(sign, [right * 1.92, V::Y * 2.62, front * 0.36], FASCIA);
    m.oriented(
        sign + front * 0.207,
        [right * 1.62, V::Y * 2.41, front * 0.07],
        WINDOW,
    );
    if b.trade == Trade::Hall {
        for i in -2..=2 {
            let end = base + front * (d + 0.54) + right * (2.11 * f64::from(i));
            m.cylinder(end, end + V::Y * 5.46, 0.233, 10, STONE);
        }
        m.oriented(
            base + front * (d + 0.32) + V::Y * 5.56,
            [right * (w * 2.), V::Y * 0.61, front * 1.72],
            copper,
        );
        m.stencil(
            "MARKET HALL",
            base + front * (d + 1.21) + V::Y * 5.56,
            right,
            V::Y,
            0.412,
            SIGN,
        );
    }
}

pub fn coppercross(seed: u32) -> Surface {
    let mut m = Surface::default();
    terminal(&mut m);
    west::district(seed, |lots| {
        for lot in lots {
            shop(&mut m, lot);
        }
    });
    m
}
