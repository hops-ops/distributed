//! A gate in the wall between two fields. Each field has the half of it on its own
//! ground, and this is one of them: x runs along the wall and y from its face to its back.
use super::*;

/// The way through it (mm), and how high its piers are above the ground.
const WAY: i16 = 5000;
const HIGH: i16 = 3900;
/// How much of the wall a pier takes, and how deep that is there.
const PIER: i16 = fence::JAMB * MM;
const DEEP: i16 = fence::SIZE[1] * MM;
/// How far the piers stand out from the wall, and the slabs on them from both.
const PROUD: i16 = 150;
const LIP: i16 = 50;
/// How far they go into the ground, and how high they are from there.
const FOOT: i16 = fence::FOOT * MM;
const TOP: i16 = FOOT + HIGH;
const PLINTH: i16 = 390;
const SLAB: i16 = 170;
/// How high the ring is, and of how many stones.
const RING: i16 = 530;
const STONES: u16 = 17;
/// What spans the way, and the slabs below that: a stone that is set with iron cramps, as
/// mortar does not hold a ring as thin as this one.
const SPAN: Material = Material::Limestone;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Gate {
    pub region: Region,
    /// An arch, or a beam of oak.
    pub arch: bool,
}

impl Gate {
    pub const DEPTH: f32 = FOOT as f32 * 1e-3;

    /// How long and deep it is (m).
    pub fn size(self) -> [f32; 2] {
        [WAY + 2 * PIER, DEEP + PROUD].map(|v| f32::from(v) * 1e-3)
    }

    pub fn plan(self, key: u32, on: Frame) -> Plan {
        let mut yard = Yard {
            plan: Plan::new(on),
            key,
            rolls: 0,
        };
        let long = WAY + 2 * PIER;
        let what = dressed(self.region);
        // Courses about as high as those of the wall, one above the other.
        let above = TOP - SLAB - PLINTH;
        let courses = above / 320;
        let level = |i: i16| match i {
            0 => 0,
            i => PLINTH + (i32::from(above) * i32::from(i - 1) / i32::from(courses)) as i16,
        };
        for right in [false, true] {
            let mut lay = |[a, b]: Span, [low, high]: Span, out: i16, what: Material| {
                let [a, b] = if right { [long - b, long - a] } else { [a, b] };
                yard.put(0, [[a, -out, low], [b, DEEP + PROUD, high]], what);
            };
            for i in 0..=courses {
                let up = [level(i), level(i + 1)];
                match (i, i % 3) {
                    (0, _) => lay([0, PIER], up, LIP, what),
                    (_, 0) => lay([0, PIER], up, 0, what),
                    (_, k) => {
                        let cut = if k == 1 { 360 } else { 550 };
                        lay([0, cut], up, 0, what);
                        lay([cut, PIER], up, 0, what);
                    }
                }
            }
            lay([0, PIER], [TOP - SLAB, TOP], LIP, SPAN);
        }
        if self.arch {
            ring(&mut yard);
        } else {
            beam(&mut yard);
        }
        yard.plan
    }
}

/// Wedge stones from pier to pier, with a larger one at the top.
fn ring(yard: &mut Yard) {
    let hub = [PIER + WAY / 2, 0, TOP].map(|v| f32::from(v) * 1e-3);
    let step = PI / f32::from(STONES);
    for i in 0..STONES {
        let turn = 0.5 * (step * (f32::from(i) + 0.5) - 0.5 * PI);
        let on = yard.lattice(Frame {
            at: hub,
            turn: [0., turn.sin(), 0., turn.cos()],
        });
        let [more, out] = if i == STONES / 2 { [90, LIP] } else { [0, 0] };
        let radii = [WAY / 2, WAY / 2 + RING + more];
        yard.arc(on, 0.5 * step, radii, [20 - out, DEEP + PROUD], SPAN);
    }
}

/// A beam that a brace from each pier helps to carry, below a board that keeps the rain
/// off.
fn beam(yard: &mut Yard) {
    let (high, back) = (380, DEEP + PROUD - 20);
    let ends = [PIER - 450, PIER + WAY + 450];
    let mut lay = |[a, b]: Span, y: Span, [low, high]: Span, what: Material| {
        let size = [b - a, y[1] - y[0], high - low];
        yard.add(Seat::of([a, y[0], low], size, [84, 1, 1], what).paint(GREY));
    };
    lay(ends, [90, back], [TOP, TOP + high], Material::Oak);
    let board = [ends[0] - 60, ends[1] + 60];
    let up = [TOP + high, TOP + high + 45];
    lay(board, [40, back], up, Material::Pine);
    for right in [false, true] {
        let place = |x: i16| f32::from(if right { 2 * PIER + WAY - x } else { x });
        let low = [place(PIER), f32::from(TOP - 1000)];
        let top = [place(PIER + 1000), f32::from(TOP)];
        let there = |[x, z]: [f32; 2]| {
            (f32::from(PIER)..f32::from(PIER + WAY)).contains(&x) && z < f32::from(TOP)
        };
        yard.strut(&Frame::level([0.; 3]), [low, top], [170, 370], 170, there);
    }
}
