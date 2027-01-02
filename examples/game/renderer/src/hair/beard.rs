//! A short beard, grown out of the skin of a face. The skin says how far inside the edge of
//! the beard each corner of it is (vesper/fibre.mjs). The few stubs of the pit are another
//! mesh, by vesper/strands.mjs.
use super::{mix, smooth, Dice, Hair, Joint};
use glam::Vec3;

/// Ribbons on a square millimetre of skin.
const DENSITY: f32 = 1.05;
/// How many of those have three hairs, where the beard is thick. One hair to each leaves the
/// skin bare at this number of triangles.
const TUFTS: f32 = 0.75;
/// A ribbon is one piece. So short a hair shows no bend, and the hairs in a ribbon wind from
/// side to side (shade.wgsl).
pub const CORNERS: usize = 4;
/// The creator has room for the movement of so many ribbons. Kael's beard has 18,162.
pub const MOST: usize = 20_000;

/// The face, in metres.
pub struct Skin<'a> {
    pub position: &'a [[f32; 3]],
    pub normal: &'a [[f32; 3]],
    /// The face from its front, before anything gave it a shape of its own: 180 mm across,
    /// with its middle at a half, and 240 mm up, with the middle of the head at 130.
    pub chart: &'a [[f32; 2]],
    /// How far inside the edge of the beard, in millimetres.
    pub inside: &'a [f32],
    pub index: &'a [u32],
}

/// The triangle of the skin that a ribbon stands on, and the share of each of its corners.
pub type Follicle = ([u32; 3], [f32; 3]);

impl Hair {
    pub fn beard(skin: &Skin) -> (Self, Vec<Follicle>) {
        let mut hair = Self::default();
        let mut follicles = Vec::new();
        let mut dice = Dice(4099);
        for &corners in skin.index.as_chunks::<3>().0 {
            let of = corners.map(|i| i as usize);
            if of.iter().all(|&i| skin.inside[i] < -7.) {
                continue;
            }
            let [a, b, c] = of.map(|i| Vec3::from(skin.position[i]));
            let area = (b - a).cross(c - a).length() * 5e5;
            for _ in 0..(area * DENSITY + dice.roll()) as usize {
                let u = 1. - dice.roll().sqrt();
                let v = dice.roll() * (1. - u);
                let shares = [u, v, 1. - u - v];
                let blend = |of: [Vec3; 3]| of[0] * u + of[1] * v + of[2] * shares[2];
                let chart = blend(of.map(|i| {
                    let [x, y] = skin.chart[i];
                    Vec3::new(180. * x - 90., 240. * y - 130., skin.inside[i])
                }));
                let out = blend(of.map(|i| skin.normal[i].into())).normalize_or_zero();
                if hair.stubble(blend([a, b, c]), out, chart, &mut dice) {
                    follicles.push((corners, shares));
                }
            }
        }
        hair.spread();
        // Of the movement of the skin under them only as many are sent as are drawn. So their
        // numbers are in that order.
        let mut hair = hair.part(1.);
        let ribbons = hair.uv.as_chunks_mut::<2>().0.chunks_mut(CORNERS);
        let follicles = ribbons
            .enumerate()
            .map(|(number, corners)| {
                let old = (-corners[0][1]) as usize - 1;
                for uv in corners {
                    uv[1] = -1. - number as f32;
                }
                follicles[old]
            })
            .collect();
        (hair, follicles)
    }

    /// One ribbon, or none. `chart` has millimetres: across, up and inside.
    fn stubble(&mut self, root: Vec3, out: Vec3, chart: Vec3, dice: &mut Dice) -> bool {
        let Vec3 { x, y, z: line } = chart;
        let wide = x.abs();
        let lip = wide < 34. && y > -72.;
        // It thins out over the cheek and down the neck, but not at the lips.
        let swirl =
            (0.31 * x + 1.7 * (0.17 * y).sin()).sin() + (0.23 * y + 0.4 * wide.sqrt()).sin();
        let edge = if lip || wide < 20. && y > -90. {
            smooth(-1.5, 1.5, line)
        } else {
            smooth(-8., 15., line + 2.5 * swirl)
        };
        if dice.roll() > edge {
            return false;
        }
        // Out of the skin, and away from the nose, the lips and the ear. Under the jaw it lies
        // to the back. Neighbours go one way, and other neighbours another.
        let under = smooth(0.1, 0.8, -out.y);
        let down = Vec3::new(
            x.signum()
                * if lip {
                    1.2 * smooth(0., 9., wide)
                } else {
                    -0.12
                },
            -1.,
            mix(0.2, -0.9, under),
        );
        let way = (down - out * down.dot(out)).normalize_or_zero();
        let side = out.cross(way);
        let turn = 0.17 * swirl + 0.9 * dice.around();
        let chin = smooth(-78., -100., y) * smooth(50., 25., wide);
        let mut length = mix(6., 9., chin) * mix(0.5, 1., edge) * mix(0.5, 1.3, dice.roll());
        if lip {
            // Trimmed at the lip.
            length = length.min(1. + 1.1 * (y + 58. + 0.012 * x * x).max(0.));
        }
        let tuft = line > 1. && dice.roll() < TUFTS * smooth(0.3, 1., edge);
        let light = 0.2 * mix(0.6, 1.2, dice.roll());
        // It leaves the skin at an angle.
        let rise = mix(0.33, 0.66, dice.roll());
        let run = way * turn.cos() + side * turn.sin();
        let at = root - out * 0.0003;
        let number = self.position.len() / 3 / CORNERS;
        let joint = |arc: f32, light: f32, place: f32| Joint {
            at: at + (run * rise.cos() + out * rise.sin()) * arc,
            out,
            // It does not sway, and portrait.wgsl has to know which one it is.
            sway: -1. - number as f32,
            light,
            place,
        };
        let joints = [
            joint(0., 0.45 * light, 0.2),
            joint(0.001 * length, 1.1 * light, 0.8),
        ];
        let (half, hairs) = if tuft { (0.0005, 3) } else { (0.00019, 1) };
        self.ribbon(&joints, half, hairs, dice.roll());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat cheek and mouth, 80 mm across and 100 mm down from the nose, with the edge of
    /// the beard 30 mm from its top.
    fn grow() -> (Hair, Vec<Follicle>) {
        let (mut position, mut chart, mut inside, mut index) = (vec![], vec![], vec![], vec![]);
        for row in 0..=50_u32 {
            for column in 0..=40_u32 {
                let [x, y] = [2. * column as f32 - 40., -40. - 2. * row as f32];
                position.push([0.001 * x, 0.001 * y, 0.]);
                chart.push([(x + 90.) / 180., (y + 130.) / 240.]);
                inside.push((-70. - y).clamp(-9., 16.));
                if row < 50 && column < 40 {
                    let a = 41 * row + column;
                    index.extend([a, a + 41, a + 1, a + 1, a + 41, a + 42]);
                }
            }
        }
        Hair::beard(&Skin {
            position: &position,
            normal: &vec![[0., 0., 1.]; position.len()],
            chart: &chart,
            inside: &inside,
            index: &index,
        })
    }

    /// Where each ribbon begins, and how long it is, in millimetres.
    fn hairs(hair: &Hair) -> Vec<(Vec3, f32)> {
        let corners = hair.position.as_chunks::<3>().0;
        corners
            .chunks(CORNERS)
            .map(|ribbon| {
                let joints: Vec<_> = ribbon.iter().step_by(2).map(|at| Vec3::from(*at)).collect();
                let long = joints.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
                (1000. * joints[0], 1000. * long)
            })
            .collect()
    }

    #[test]
    fn every_hair_of_a_beard_stands_on_its_own_piece_of_skin() {
        let (hair, follicles) = grow();
        assert!(!follicles.is_empty());
        assert_eq!(hair.position.len(), 3 * CORNERS * follicles.len());
        for ((of, shares), (root, _)) in follicles.iter().zip(hairs(&hair)) {
            assert!(of.iter().all(|&corner| corner < 41 * 51));
            let skin = of.map(|i| Vec3::new(2. * (i % 41) as f32, -2. * (i / 41) as f32, 0.));
            let at: Vec3 = skin
                .iter()
                .zip(shares)
                .map(|(at, &share)| *at * share)
                .sum();
            let away = root.distance(at - Vec3::new(40., 40., 0.));
            assert!(away < 0.4, "{root} is {away} mm from its skin");
            assert!((shares.iter().sum::<f32>() - 1.).abs() < 1e-4, "{shares:?}");
            assert!(shares.iter().all(|share| *share >= -1e-6), "{shares:?}");
        }
        // The shader finds the movement of that piece by the number of the hair.
        let ribbons = hair.uv.as_chunks::<2>().0.chunks(CORNERS);
        for (number, corners) in ribbons.enumerate() {
            assert!(corners.iter().all(|uv| uv[1] == -1. - number as f32));
        }
        // It is sent for the first so many, and as many are drawn.
        for (i, quad) in hair.index.as_chunks::<6>().0.iter().enumerate() {
            assert!(quad.iter().all(|&corner| corner as usize / CORNERS == i));
        }
    }

    #[test]
    fn a_beard_is_short_and_thins_out_at_its_edge() {
        let hairs = hairs(&grow().0);
        assert!(hairs.iter().all(|(_, long)| (0.5..12.).contains(long)));
        let rows = |from: f32, to: f32| {
            let within = |(root, _): &&(Vec3, f32)| (from..to).contains(&(-70. - root.y));
            hairs.iter().filter(within).count()
        };
        let [bare, edge, thick] = [rows(-30., -8.), rows(-2., 3.), rows(20., 25.)];
        assert_eq!(bare, 0);
        assert!(0 < edge && 4 * edge < 3 * thick, "{edge} {thick}");
    }
}
