//! What people put into a building. Each thing stands on a lattice of its own,
//! with the middle of its foot at the origin, so that it can stand askew.
use super::{
    about,
    goods::{CLAY, STONE},
    house::{
        carpentry::parts,
        chimney::{BOWL, PIPE, SHADE},
    },
    material::{AGED, LIT, VESSEL},
    Form, Frame, Material, Plan, Seat,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use Material::{Ceramic, Glass, Glasswool, Iron, Oak, Pine};

type V3I = [i16; 3];

/// What wool is woven to: a red blanket, and linen. Straw is as light.
pub const RED: u8 = 1;
pub const LINEN: u8 = 2;
pub const STRAW: u8 = 13;

const fn round(profile: &'static [[f32; 2]]) -> Form {
    Form::Round { profile, flutes: 0 }
}
pub const JUG: Form = round(&[
    [0., 0.62],
    [0.12, 0.82],
    [0.38, 1.],
    [0.62, 0.86],
    [0.8, 0.52],
    [1., 0.6],
]);
pub const MUG: Form = round(&[[0., 0.86], [0.1, 1.], [0.6, 0.9], [1., 0.96]]);
const POT: Form = round(&[
    [0., 0.45],
    [0.15, 0.8],
    [0.45, 1.],
    [0.8, 0.84],
    [0.9, 0.8],
    [1., 0.9],
]);
const GLOBE: Form = round(&[[0., 0.7], [0.4, 1.], [0.8, 0.62], [1., 0.6]]);

/// The radius of a cask and of a butt at some heights.
pub static CASK: [[f32; 2]; 7] = [
    [0., 0.82],
    [0.17, 0.91],
    [0.34, 0.98],
    [0.5, 1.],
    [0.66, 0.98],
    [0.83, 0.91],
    [1., 0.82],
];
pub static BUTT: [[f32; 2]; 2] = [[0., 1.], [1., 0.84]];

impl Plan {
    /// A lattice on another one, turned and then moved (mm).
    pub(super) fn part(&mut self, on: u16, at: V3I, turn: [f32; 4]) -> u16 {
        let at = at.map(|v| f32::from(v) * 1e-3);
        let frame = Frame { at, turn }.on(&self.frames[usize::from(on)]);
        self.frames.push(frame);
        (self.frames.len() - 1) as u16
    }

    /// The same, turned about z only.
    pub(super) fn spot(&mut self, on: u16, at: V3I, turn: f32) -> u16 {
        self.part(on, at, about(2, turn))
    }

    fn put(&mut self, on: u16, seat: Seat) {
        self.seats.push(seat.on(on));
    }

    fn oak(&mut self, on: u16, at: V3I, size: V3I) {
        self.put(on, Seat::new(at, size, Oak));
    }

    /// Something round about an upright axis over a place.
    pub(super) fn turned(
        &mut self,
        on: u16,
        [x, y, z]: V3I,
        [wide, tall]: [i16; 2],
        material: Material,
        form: Form,
    ) {
        let paint = match material {
            Iron => VESSEL,
            Glass => LIT,
            // What one pours from was dipped into a glaze.
            Ceramic if tall > wide => STONE | VESSEL,
            Ceramic => CLAY | VESSEL,
            _ => 0,
        };
        let seat = Seat::new(
            [x - wide / 2, y - wide / 2, z],
            [wide, wide, tall],
            material,
        );
        self.put(on, seat.form(form).paint(paint));
    }

    /// Boards on four legs, with rails between those.
    pub(super) fn table(&mut self, on: u16, [long, deep, tall]: V3I) {
        const LEG: i16 = 80;
        const TOP: i16 = 40;
        const RAIL: i16 = 100;
        let under = tall - TOP;
        let (x, y) = (long / 2 - 110, deep / 2 - 60);
        for a in [-x, x - LEG] {
            for b in [-y, y - LEG] {
                self.oak(on, [a, b, 0], [LEG, LEG, under]);
            }
            self.oak(
                on,
                [a + 20, LEG - y, under - RAIL],
                [40, 2 * (y - LEG), RAIL],
            );
        }
        for b in [-y, y - LEG] {
            self.oak(
                on,
                [LEG - x, b + 20, under - RAIL],
                [2 * (x - LEG), 40, RAIL],
            );
        }
        for [b, wide] in parts([-deep / 2, deep / 2], 3) {
            self.oak(on, [-long / 2, b, under], [long, wide, TOP]);
        }
    }

    /// A plank on two boards that stand upright, with a third one between them.
    pub(super) fn bench(&mut self, on: u16, [long, deep, tall]: V3I) {
        const THICK: i16 = 45;
        let (x, under) = (long / 2 - 130, tall - THICK);
        for a in [-x, x - THICK] {
            self.oak(on, [a, 20 - deep / 2, 0], [THICK, deep - 40, under]);
        }
        self.oak(
            on,
            [THICK - x, -14, under - 110],
            [2 * (x - THICK), 28, 110],
        );
        self.oak(on, [-long / 2, -deep / 2, under], [long, deep, THICK]);
    }

    /// A round seat on three legs.
    pub(super) fn stool(&mut self, on: u16, [wide, tall]: [i16; 2]) {
        const LEG: i16 = 46;
        for i in 0..3 {
            let (s, c) = (TAU / 3. * i as f32).sin_cos();
            let [x, y] = [c, s].map(|v| (0.32 * v * f32::from(wide)) as i16 - LEG / 2);
            self.oak(on, [x, y, 0], [LEG, LEG, tall - 45]);
        }
        self.turned(on, [0, 0, tall - 45], [wide, 45], Oak, PIPE);
    }

    /// Staves around two heads, held together by hoops of iron.
    pub(super) fn cask(&mut self, on: u16, [wide, tall]: [i16; 2], profile: &'static [[f32; 2]]) {
        const STAVES: u8 = 14;
        const THICK: f32 = 26.;
        const HOOP: i16 = 42;
        static WIDENS: [[f32; 2]; 2] = [[0., 0.965], [1., 1.]];
        static NARROWS: [[f32; 2]; 2] = [[0., 1.], [1., 0.965]];
        let radius = 0.5 * f32::from(wide);
        self.ring(on, STAVES, [radius, THICK], [0, tall], profile, Oak);
        let out = |z: i16| radius * Form::wide(profile, f32::from(z) / f32::from(tall));
        for z in [40, tall - 65] {
            let within = 2. * (out(z).min(out(z + 25)) - THICK) - 2.;
            self.turned(on, [0, 0, z], [within as i16, 25], Oak, PIPE);
        }
        for z in [18, tall / 4, tall * 3 / 4 - HOOP, tall - 18 - HOOP] {
            let narrows = out(z) > out(z + HOOP);
            let of = if narrows { &NARROWS } else { &WIDENS };
            let out = out(z).max(out(z + HOOP)) + 5.;
            self.ring(on, 4, [out, 5.], [z, z + HOOP], of, Iron);
        }
    }

    /// So many parts of a ring around z, whose outer face is that far out where
    /// it is widest.
    pub(super) fn ring(
        &mut self,
        on: u16,
        count: u8,
        [out, thick]: [f32; 2],
        up: [i16; 2],
        profile: &'static [[f32; 2]],
        material: Material,
    ) {
        let half = PI / f32::from(count);
        let inner = 1. - thick / out;
        let least = profile.iter().map(|p| p[1]).fold(1., f32::min);
        let foot = (out * inner * half.cos() * least).round() as i16;
        let long = (2. * out * half.sin()).round() as i16;
        let at = [-long / 2, foot, up[0]];
        let size = [long, out.round() as i16 - foot, up[1] - up[0]];
        let grid = Seat::new(at, size, material).grid;
        let seat = Seat::of(at, size, [grid[0], 1, grid[2]], material).form(Form::Stave {
            half,
            inner,
            profile,
        });
        for i in 0..count {
            let part = self.spot(on, [0; 3], 2. * half * f32::from(i));
            self.put(part, seat);
        }
    }

    /// Logs along x in rows on top of each other, so many in each. Those of a row
    /// lie between two of the one below.
    pub(super) fn logs(&mut self, on: u16, [long, wide]: [i16; 2], rows: &[i16], paint: u8) {
        // Bark gives a little where it lies.
        let on = self.part(on, [-long / 2, 0, -6], about(1, FRAC_PI_2));
        for (row, &count) in rows.iter().enumerate() {
            let up = wide * 87 / 100 * row as i16;
            for i in 0..count {
                let y = (2 * i - count) * wide / 2;
                // Nobody lays them flush.
                let out = (row as i16 * 7 + i * 5) % 6 * 7 - 17;
                let seat = Seat::new([-up - wide, y, out], [wide, wide, long], Pine);
                self.put(on, seat.form(PIPE).paint(paint));
            }
        }
    }

    /// A lamp with a globe of glass, which hangs by a rod from the origin.
    pub(super) fn lantern(&mut self, on: u16, rod: i16) {
        let foot = -rod - 260;
        self.turned(on, [0, 0, foot], [150, 45], Iron, SHADE);
        self.turned(on, [0, 0, foot + 45], [120, 140], Glass, GLOBE);
        self.turned(on, [0, 0, foot + 185], [140, 60], Iron, SHADE);
        for x in [-78, 70] {
            self.put(on, Seat::new([x, -4, foot + 10], [8, 8, 242], Iron));
        }
        self.put(on, Seat::new([-78, -4, foot + 252], [156, 8, 8], Iron));
        self.put(on, Seat::new([-5, -5, -rod], [10, 10, rod], Iron));
    }

    /// A pot with a lid, which hangs by a chain from the origin.
    pub(super) fn kettle(&mut self, on: u16, chain: i16, [wide, tall]: [i16; 2]) {
        let rim = -chain - wide / 2;
        self.turned(on, [0, 0, rim - tall], [wide, tall], Iron, POT);
        self.turned(on, [0, 0, rim], [wide * 9 / 10, 22], Iron, SHADE);
        let ear = wide * 2 / 5;
        for x in [-ear - 12, ear] {
            self.put(
                on,
                Seat::new([x, -6, rim - 40], [12, 12, -chain - rim + 40], Iron),
            );
        }
        self.put(
            on,
            Seat::new([-ear - 12, -6, -chain], [2 * ear + 24, 12, 12], Iron),
        );
        self.put(
            on,
            Seat::new([-9, -9, 12 - chain], [18, 18, chain - 12], Iron),
        );
    }

    /// A pan that hangs by its handle from a nail at the origin. The wall is where x
    /// begins.
    pub(super) fn pan(&mut self, on: u16, [wide, long]: [i16; 2]) {
        self.put(on, Seat::new([0, -6, 0], [45, 12, 12], Iron));
        self.put(on, Seat::new([16, -12, -long], [10, 24, long], Iron));
        let flat = self.part(on, [0; 3], about(1, FRAC_PI_2));
        let pan = Seat::new([long, -wide / 2, 8], [wide, wide, 48], Iron);
        self.put(flat, pan.form(BOWL).paint(VESSEL));
    }

    /// Shelves of old boards with dishes on them. Its back is where y ends.
    pub(super) fn shelves(&mut self, on: u16, [long, deep, tall]: V3I) {
        const THICK: i16 = 28;
        let (x, y) = (long / 2, deep / 2);
        for a in [-x, x - THICK] {
            self.oak(on, [a, -y, 0], [THICK, deep, tall]);
        }
        let levels = [120, tall * 2 / 5, tall * 3 / 5, tall * 4 / 5, tall - THICK];
        for z in levels {
            self.oak(on, [THICK - x, -y, z], [long - 2 * THICK, deep, THICK]);
        }
        let (jug, mug, bowl) = ((JUG, [170, 230]), (MUG, [95, 105]), (BOWL, [210, 85]));
        for (level, dishes) in [
            (0, &[(JUG, [300, 260]), (BOWL, [330, 200])][..]),
            (1, &[(BOWL, [260, 120]), bowl, jug, (BOWL, [240, 110])]),
            (2, &[mug, bowl, jug, mug]),
            (3, &[bowl, mug, mug, jug, bowl]),
        ] {
            for ([x, wide], (form, size)) in parts([-x, x], dishes.len() as i16).zip(dishes) {
                let at = [x + wide / 2, 0, levels[level] + THICK];
                self.turned(on, at, *size, Ceramic, *form);
            }
        }
    }

    /// A bed in a box of boards that keeps the draught out. One gets in where y
    /// begins.
    pub(super) fn box_bed(&mut self, on: u16, [long, deep, tall]: V3I) {
        const POST: i16 = 60;
        const BOARD: i16 = 22;
        let (x, y) = (long / 2, deep / 2);
        let (a, b) = (x - POST, y - POST);
        let mut pine = |at: V3I, size: V3I| {
            self.put(on, Seat::new(at, size, Pine).paint(AGED));
        };
        for x in [-x, a] {
            for y in [-y, b] {
                pine([x, y, 0], [POST, POST, tall]);
            }
            for [y, wide] in parts([-b, b], 5) {
                pine([x + 19, y, 0], [BOARD, wide, tall]);
            }
        }
        for [x, wide] in parts([-a, a], 10) {
            pine([x, b + 19, 0], [wide, BOARD, tall]);
        }
        // Boards below and above the way in, a door on one side of it, and a roof.
        let front = 12 - y;
        let sill = 500;
        for [z, tall] in parts([90, sill], 2) {
            pine([-a, front, z], [2 * a, BOARD, tall]);
        }
        let head = tall - 230;
        pine([-a, front, head], [2 * a, BOARD, 230]);
        for [x, wide] in parts([a - 540, a], 3) {
            pine([x, front, sill], [wide, BOARD, head - sill]);
        }
        for [y, wide] in parts([-y - 30, y], 5) {
            pine([-x - 25, y, tall], [long + 50, wide, BOARD]);
        }
        // Slats on two ledges.
        let ledge = 300;
        for y in [front + BOARD, b + 19 - 40] {
            pine([-a, y, ledge], [2 * a, 40, 50]);
        }
        let within = [front + BOARD, b + 19];
        for [x, wide] in parts([-a, a], 9) {
            pine(
                [x + 20, within[0], ledge + 50],
                [wide - 40, within[1] - within[0], BOARD],
            );
        }
        let mut wool = |at: V3I, size: V3I, paint| {
            self.put(on, Seat::new(at, size, Glasswool).paint(paint));
        };
        let (foot, top) = (ledge + 50 + BOARD, 530);
        let inside = [within[0] + 2, within[1] - within[0] - 4];
        wool(
            [4 - a, inside[0], foot],
            [2 * a - 8, inside[1], top - foot],
            LINEN,
        );
        wool(
            [30 - a, inside[0] + 120, top],
            [340, inside[1] - 200, 110],
            LINEN,
        );
        // The blanket hangs over the board in front, as far as the door.
        let (cover, end) = (420 - a, a - 545);
        wool([cover, inside[0], top], [a - 8 - cover, inside[1], 16], RED);
        wool([cover, front - 14, top], [end - cover, 16 + BOARD, 16], RED);
        wool([cover, front - 14, top - 260], [end - cover, 13, 260], RED);
    }
}
