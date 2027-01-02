//! Where a piece belongs, how large it is and which form it has, and the voxels
//! that it is made of.
use super::{
    goods,
    material::{COALS, COATED, LATHED, LIT, SHADE},
    Breaks, Material, Relief, BARK, BURNING, CELL, MOST, V3, VESSEL,
};

/// How a block of voxels is bent into the shape of a piece. All of it is on a
/// cube from 0 to 1, whatever the size of the piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Block,
    /// A stone of an arch: at its foot it is this part of its width along x.
    Wedge(f32),
    /// Its top leans along x. How high it is at both ends, from 0 to 1.
    Slope([f32; 2]),
    /// A block with so many bars up each of its four sides and sharp grooves
    /// between them, like a triglyph.
    Bars(u8),
    /// A stone of a ring, like those of a round tower or of an arch: x goes
    /// around it, y along its axis and z out from there.
    Arc {
        /// Half of the angle that it spans.
        half: f32,
        /// The radius within, as a part of the one without.
        inner: f32,
        /// By which part of itself the radius without is less where y ends.
        lean: f32,
    },
    /// A stave of a cask, or a part of its hoop: x goes around an upright axis and
    /// y out from there.
    Stave {
        /// Half of the angle that it spans.
        half: f32,
        /// The radius within, as a part of the one without.
        inner: f32,
        /// The radius at some heights, as of something round.
        profile: &'static [[f32; 2]],
    },
    /// A picket: from this part of its height on it narrows along x to a blunt
    /// point.
    Point(f32),
    /// A stone of an obelisk: at its top it is this part of its width along x and y.
    Spire(f32),
    /// Round about z, like a drum of a column, a capital or a chimney pot.
    Round {
        /// Its radius at some heights, from 0 to 1 both, the lowest first.
        profile: &'static [[f32; 2]],
        /// How many flutes run up its side: as many on each quarter.
        flutes: u8,
    },
    /// About z as well, but as far out as a sculptor left it: a part of a statue
    /// or of a vase with leaves.
    Carved(&'static Relief),
    /// Rolled steel, the same all along z: at places across y, in order, from
    /// where to where it reaches along x. All from 0 to 1. Two at one place are a
    /// step.
    Rolled(&'static [[f32; 3]]),
}

/// How deep a flute is in its middle, as a part of the radius.
pub const FLUTE: f32 = 0.07;

/// As wide everywhere.
pub static DRUM: [[f32; 2]; 2] = [[0., 1.], [1., 1.]];

impl Form {
    /// Whether it fills its box, but for what is carved into its sides.
    pub fn is_box(&self) -> bool {
        matches!(self, Self::Block | Self::Bars(_) | Self::Rolled(_))
    }

    pub(super) fn is_round(&self) -> bool {
        matches!(self, Self::Round { .. } | Self::Carved(_))
    }

    /// How far out something round is in a direction from its axis and at a
    /// height.
    fn far(&self, on: [f32; 2], z: f32) -> f32 {
        match *self {
            Self::Round { profile, .. } => Self::wide(profile, z),
            Self::Carved(relief) => relief.at(on, z),
            _ => 1.,
        }
    }

    /// How high a slope is at a place along it.
    fn high([a, b]: [f32; 2], x: f32) -> f32 {
        a + (b - a) * x
    }

    /// How wide something with straight sides is along x or y at a height.
    pub fn across(&self, axis: usize, z: f32) -> f32 {
        const BLUNT: f32 = 0.1;
        match *self {
            Self::Spire(top) => 1. - (1. - top) * z,
            _ if axis > 0 => 1.,
            Self::Wedge(foot) => foot + (1. - foot) * z,
            Self::Point(from) => 1. - (1. - BLUNT) * ((z - from) / (1. - from)).max(0.),
            _ => 1.,
        }
    }

    /// Where the box of a stave begins, as a part of its largest radius.
    fn foot(half: f32, inner: f32, profile: &[[f32; 2]]) -> f32 {
        inner * half.cos() * profile.iter().map(|p| p[1]).fold(1., f32::min)
    }

    /// How wide something round is at a height.
    pub fn wide(profile: &[[f32; 2]], z: f32) -> f32 {
        let above = profile.iter().position(|p| p[0] >= z);
        match above {
            Some(0) => profile[0][1],
            Some(i) => {
                let ([z0, r0], [z1, r1]) = (profile[i - 1], profile[i]);
                r0 + (r1 - r0) * (z - z0) / (z1 - z0).max(1e-6)
            }
            None => profile.last().map_or(1., |p| p[1]),
        }
    }

    pub fn bend(&self, [x, y, z]: V3) -> V3 {
        match *self {
            Self::Block | Self::Bars(_) | Self::Rolled(_) => [x, y, z],
            Self::Wedge(_) | Self::Point(_) | Self::Spire(_) => [
                0.5 + (x - 0.5) * self.across(0, z),
                0.5 + (y - 0.5) * self.across(1, z),
                z,
            ],
            Self::Slope(ends) => [x, y, z * Self::high(ends, x)],
            Self::Arc { half, inner, lean } => {
                let r = inner + (1. - lean * y - inner) * z;
                let (s, c) = ((2. * x - 1.) * half).sin_cos();
                let foot = inner * half.cos();
                [
                    0.5 + 0.5 * r * s / half.sin(),
                    y,
                    (r * c - foot) / (1. - foot),
                ]
            }
            Self::Stave {
                half,
                inner,
                profile,
            } => {
                let r = (inner + (1. - inner) * y) * Self::wide(profile, z);
                let (s, c) = ((2. * x - 1.) * half).sin_cos();
                let foot = Self::foot(half, inner, profile);
                [
                    0.5 + 0.5 * r * s / half.sin(),
                    (r * c - foot) / (1. - foot),
                    z,
                ]
            }
            Self::Round { .. } | Self::Carved(_) => {
                // The square becomes a disc, its rim the circle.
                let (u, v) = (2. * x - 1., 2. * y - 1.);
                let x = u * (1. - 0.5 * v * v).max(0.).sqrt();
                let y = v * (1. - 0.5 * u * u).max(0.).sqrt();
                let r = 0.5 * self.far([x, y], z);
                [0.5 + r * x, 0.5 + r * y, z]
            }
        }
    }

    /// Where [`Form::bend`] took a point from.
    pub fn unbend(&self, [x, y, z]: V3) -> V3 {
        match *self {
            Self::Block | Self::Bars(_) | Self::Rolled(_) => [x, y, z],
            Self::Wedge(_) | Self::Point(_) | Self::Spire(_) => [
                0.5 + (x - 0.5) / self.across(0, z).max(1e-3),
                0.5 + (y - 0.5) / self.across(1, z).max(1e-3),
                z,
            ],
            Self::Slope(ends) => [x, y, z / Self::high(ends, x).max(1e-3)],
            Self::Arc { half, inner, lean } => {
                let foot = inner * half.cos();
                let (a, b) = ((2. * x - 1.) * half.sin(), foot + (1. - foot) * z);
                let deep = 1. - lean * y - inner;
                [
                    0.5 + 0.5 * a.atan2(b) / half,
                    y,
                    (a.hypot(b) - inner) / deep.max(1e-3),
                ]
            }
            Self::Stave {
                half,
                inner,
                profile,
            } => {
                let foot = Self::foot(half, inner, profile);
                let (a, b) = ((2. * x - 1.) * half.sin(), foot + (1. - foot) * y);
                let r = a.hypot(b) / Self::wide(profile, z).max(1e-3);
                [0.5 + 0.5 * a.atan2(b) / half, (r - inner) / (1. - inner), z]
            }
            Self::Round { .. } | Self::Carved(_) => {
                let (x, y) = (x - 0.5, y - 0.5);
                let r = 0.5 * self.far([x, y], z).max(1e-3);
                let (x, y) = (x / r, y / r);
                // Outside of the circle it stays outside.
                let far = (x * x + y * y).sqrt();
                let over = far.max(1.);
                let (x, y) = (x / over, y / over);
                let root = |v: f32| v.max(0.).sqrt();
                let twice = std::f32::consts::SQRT_2 * 2.;
                let side = |a: f32, b: f32| {
                    let c = 2. + a * a - b * b;
                    0.5 * (root(c + twice * a) - root(c - twice * a)) * over
                };
                [0.5 + 0.5 * side(x, y), 0.5 + 0.5 * side(y, x), z]
            }
        }
    }

    /// Which part of its box it fills.
    pub fn fills(&self) -> f32 {
        match *self {
            Self::Rolled(section) => {
                let band = |w: &[[f32; 3]]| {
                    0.5 * (w[1][0] - w[0][0]) * (w[0][2] - w[0][1] + w[1][2] - w[1][1])
                };
                section.windows(2).map(band).sum()
            }
            Self::Block | Self::Bars(_) => 1.,
            Self::Wedge(foot) => 0.5 * (1. + foot),
            Self::Point(from) => from + 0.5 * (1. - from) * (1. + self.across(0, 1.)),
            Self::Spire(top) => (1. + top + top * top) / 3.,
            Self::Slope(ends) => Self::high(ends, 0.5),
            Self::Arc { half, inner, lean } => {
                let out = 1. - lean + lean * lean / 3.;
                half * (out - inner * inner) / (2. * half.sin() * (1. - inner * half.cos()))
            }
            Self::Stave {
                half,
                inner,
                profile,
            } => {
                let foot = Self::foot(half, inner, profile);
                let ring = half * (1. - inner * inner) * Self::square(profile);
                ring / (2. * half.sin() * (1. - foot))
            }
            Self::Round { profile, flutes } => {
                let hollow = if flutes > 0 {
                    FLUTE * (4. - 1.6 * FLUTE) / 3.
                } else {
                    0.
                };
                let disc = std::f32::consts::FRAC_PI_4 * (1. - hollow);
                disc * Self::square(profile)
            }
            Self::Carved(relief) => std::f32::consts::FRAC_PI_4 * relief.square,
        }
    }

    /// The mean of the square of a radius over all heights.
    fn square(profile: &[[f32; 2]]) -> f32 {
        let at = |i: i32| Self::wide(profile, (i as f32 + 0.5) / 16.).powi(2);
        (0..16).map(at).sum::<f32>() / 16.
    }
}

/// Where a piece belongs, on a lattice of millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    /// Which of [`Plan::frames`](super::Plan::frames).
    pub frame: u16,
    /// Its lower corner (mm).
    pub at: [i16; 3],
    /// With its share of the joints around it (mm).
    pub size: [i16; 3],
    /// How many voxels it has along each side.
    pub grid: [u8; 3],
    pub form: Form,
    pub material: Material,
    /// 0 is bare. What the others are is up to the material.
    pub paint: u8,
    /// The voxels of a whole piece. A stone can be cut to fit under a roof.
    pub cells: Cells,
}

impl Seat {
    /// A block, on the first lattice, with voxels as its material has them.
    pub fn new(at: [i16; 3], size: [i16; 3], material: Material) -> Self {
        let [across, along] = material.traits().voxel;
        let long = (0..3).max_by_key(|&k| size[k]).unwrap_or(0);
        let mut target: V3 =
            std::array::from_fn(|k| f32::from(if k == long { along } else { across }));
        // Larger ones where there are the most, if there would be too many.
        let grid = loop {
            let grid: V3 =
                std::array::from_fn(|k| (f32::from(size[k]) / target[k]).round().max(1.));
            if grid.iter().product::<f32>() <= MOST as f32 && grid.iter().all(|&n| n < 256.) {
                break grid.map(|n| n as u8);
            }
            let most = (0..3).max_by(|&a, &b| grid[a].total_cmp(&grid[b]));
            target[most.unwrap_or(long)] *= 1.05;
        };
        Self::of(at, size, grid, material)
    }

    /// A block with this many voxels.
    pub fn of(at: [i16; 3], size: [i16; 3], grid: [u8; 3], material: Material) -> Self {
        Self {
            frame: 0,
            at,
            size,
            grid,
            form: Form::Block,
            material,
            paint: 0,
            cells: Cells::full(grid.iter().map(|&n| usize::from(n)).product()),
        }
    }

    /// A rough stone or an old timber: place and size in voxels of [`CELL`].
    pub fn rough(at: [i16; 3], size: [i16; 3], material: Material) -> Self {
        let mm = |v: i16| v * (CELL * 1e3) as i16;
        Self::of(at.map(mm), size.map(mm), size.map(|v| v as u8), material)
    }

    pub fn on(self, frame: u16) -> Self {
        Self { frame, ..self }
    }

    pub fn form(self, form: Form) -> Self {
        Self { form, ..self }
    }

    /// Its voxels this close to a place on its lattice went long ago (mm).
    pub fn chip(&mut self, at: [i16; 3], wide: f32) {
        for i in 0..self.volume() {
            let p = self.middle(i);
            let off: V3 = std::array::from_fn(|k| p[k] * 1e3 - f32::from(at[k]));
            if off.iter().map(|v| v * v).sum::<f32>() < wide * wide {
                self.cells.take(i);
            }
        }
    }

    pub fn paint(self, paint: u8) -> Self {
        Self { paint, ..self }
    }

    /// As it is on the other side of a lattice that is `wide` along x (mm). Whatever is
    /// carved or rolled is taken to have two like sides.
    pub(super) fn mirrored(&self, wide: i16) -> Self {
        let mut cells = Cells::default();
        for i in self.cells.iter() {
            let [x, y, z] = self.voxel(i);
            cells.put(self.index([self.grid[0] - 1 - x, y, z]));
        }
        let [x, y, z] = self.at;
        Self {
            at: [wide - x - self.size[0], y, z],
            form: match self.form {
                Form::Slope([from, to]) => Form::Slope([to, from]),
                form => form,
            },
            cells,
            ..*self
        }
    }

    /// How it comes apart.
    pub fn breaks(&self) -> Breaks {
        match (self.material, self.paint) {
            (Material::Plasterboard, LATHED) => Breaks::Flakes,
            _ => self.material.traits().breaks,
        }
    }

    pub fn volume(&self) -> usize {
        self.grid.iter().map(|&n| usize::from(n)).product()
    }

    /// Whether one can look into it, like into a cup.
    pub fn is_hollow(&self) -> bool {
        self.paint & VESSEL != 0
    }

    /// kg of one voxel.
    pub(super) fn weight(&self) -> f32 {
        let all: f32 = self.size.iter().map(|&v| f32::from(v) * 1e-3).product();
        let wall = if self.is_hollow() { 0.25 } else { 1. };
        all * wall * self.form.fills() * self.material.traits().density / self.volume() as f32
    }

    /// Edges of a voxel (m).
    pub fn cell(&self) -> V3 {
        std::array::from_fn(|k| f32::from(self.size[k]) * 1e-3 / f32::from(self.grid[k]))
    }

    pub fn index(&self, [x, y, z]: [u8; 3]) -> usize {
        let [nx, ny, _] = self.grid.map(usize::from);
        usize::from(x) + nx * (usize::from(y) + ny * usize::from(z))
    }

    /// Voxel `i`, counted along x, then y, then z.
    pub fn voxel(&self, i: usize) -> [u8; 3] {
        let [nx, ny, _] = self.grid.map(usize::from);
        [i % nx, i / nx % ny, i / (nx * ny)].map(|v| v as u8)
    }

    /// Where on the lattice something is that is so many voxels from the lower
    /// corner (m).
    pub fn point(&self, voxels: V3) -> V3 {
        let unit = std::array::from_fn(|k| voxels[k] / f32::from(self.grid[k]));
        let unit = self.form.bend(unit);
        std::array::from_fn(|k| (f32::from(self.at[k]) + f32::from(self.size[k]) * unit[k]) * 1e-3)
    }

    /// The middle of all its voxels, on the lattice (m). Only what is carved is
    /// uneven along y, so one row through others will do.
    pub(super) fn center(&self) -> V3 {
        if let Form::Carved(_) = self.form {
            let n = self.volume();
            let all = (0..n).map(|i| self.middle(i));
            return all.fold([0.; 3], |sum, p| {
                std::array::from_fn(|k| sum[k] + p[k] / n as f32)
            });
        }
        let [x, y, z] = self.grid;
        let n = f32::from(x) * f32::from(z);
        let row = (0..x).flat_map(|x| (0..z).map(move |z| [x, z].map(|v| f32::from(v) + 0.5)));
        row.map(|[x, z]| self.point([x, 0.5 * f32::from(y), z]))
            .fold([0.; 3], |sum, p| std::array::from_fn(|k| sum[k] + p[k] / n))
    }

    /// The middle of a voxel, on the lattice (m).
    pub fn middle(&self, i: usize) -> V3 {
        self.point(self.voxel(i).map(|v| f32::from(v) + 0.5))
    }

    /// The voxel at a point of the lattice (m), if that lies in this seat.
    pub fn find(&self, p: V3) -> Option<usize> {
        let unit: V3 =
            std::array::from_fn(|k| (p[k] * 1e3 - f32::from(self.at[k])) / f32::from(self.size[k]));
        let unit = self.form.unbend(unit);
        if unit.iter().any(|v| !(0. ..1.).contains(v)) {
            return None;
        }
        let voxel = std::array::from_fn(|k| {
            ((unit[k] * f32::from(self.grid[k])) as u8).min(self.grid[k] - 1)
        });
        Some(self.index(voxel))
    }

    /// Out of the face that something went through on its `way` to a point close
    /// behind it, on the lattice. Where that is a hole, back the way it came.
    pub(super) fn face(&self, p: V3, way: V3) -> V3 {
        const BACK: f32 = 0.03;
        let unit = |p: V3| {
            self.form.unbend(std::array::from_fn(|k| {
                (p[k] * 1e3 - f32::from(self.at[k])) / f32::from(self.size[k])
            }))
        };
        let before = std::array::from_fn(|k| p[k] - BACK * way[k]);
        let u = unit(before);
        let beside = |k: usize| (u[k] - 0.5).abs() - 0.5;
        let k = (0..3).max_by(|&a, &b| beside(a).total_cmp(&beside(b)));
        let Some(k) = k.filter(|&k| beside(k) > 0.) else {
            return way.map(|v| -v);
        };
        let slope: V3 = std::array::from_fn(|axis| {
            let mut near = p;
            near[axis] += 1e-3;
            (unit(near)[k] - unit(p)[k]) * (u[k] - 0.5).signum()
        });
        let long = slope.iter().map(|v| v * v).sum::<f32>().sqrt();
        slope.map(|v| v / long.max(1e-9))
    }

    /// The box around it, on its lattice (mm).
    pub fn ends(&self) -> [[i16; 3]; 2] {
        [self.at, std::array::from_fn(|k| self.at[k] + self.size[k])]
    }

    /// Whether it was laid by eye, like what [`Seat::rough`] makes.
    pub(super) fn is_rough(&self) -> bool {
        self.cell().iter().all(|v| (v - CELL).abs() < 1e-4)
    }

    /// Whether a body gets past it although it stands firm: wool, and what is no
    /// larger than a hand, like the knob of a door.
    pub fn gives_way(&self) -> bool {
        self.material == Material::Glasswool || self.size.iter().all(|&v| v < 100)
    }

    /// Whether one sees through it. The glass of a lamp is white.
    pub fn is_clear(&self) -> bool {
        self.material == Material::Glass && self.paint != LIT
    }

    /// Whether it is a log in a fire.
    pub fn burns(&self) -> bool {
        (self.material, self.paint) == (Material::Pine, BURNING)
    }

    /// Whether snow melts on it.
    pub fn is_warm(&self) -> bool {
        self.burns() || (self.material, self.paint) == (Material::Iron, VESSEL | COALS)
    }

    /// Whether somebody put it down there, and nothing but its weight holds it.
    pub fn is_loose(&self) -> bool {
        match self.material {
            Material::Ceramic | Material::Food => true,
            // Neither a lamp nor a gutter.
            Material::Tin => self.paint != SHADE && !COATED.contains(&self.paint),
            // A picture and a board hang on their wall, and a note sticks to a door.
            Material::Paper => ![goods::PRINT, goods::CHALK, goods::NOTE].contains(&self.paint),
            // A bottle, but neither a pane nor a lamp.
            Material::Glass => self.form.is_round() && self.is_clear(),
            // A bread board, a spoon, a log.
            Material::Pine => [goods::CARVED, goods::LOG, BARK, BURNING].contains(&self.paint),
            _ => false,
        }
    }

    /// One voxel thin.
    pub fn is_board(&self) -> bool {
        self.grid.contains(&1)
    }

    /// Whether it is wide as well as long, and not only a bar.
    pub(super) fn gives(&self) -> bool {
        !self.form.is_round() && self.volume() > usize::from(self.grid[self.long()])
    }

    /// Whether it is a sheet of steel that was rolled into waves.
    pub(super) fn is_tin(&self) -> bool {
        self.material == Material::Steel && self.form != Form::Block && self.gives()
    }

    /// Along which axis its grain runs.
    pub fn long(&self) -> usize {
        (0..3).max_by_key(|&k| self.size[k]).unwrap_or(0)
    }
}

/// A set of voxels of one seat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cells(pub(super) [u64; MOST / 64]);

impl Cells {
    pub fn full(n: usize) -> Self {
        Self(std::array::from_fn(|w| match n.saturating_sub(64 * w) {
            left @ 0..=63 => (1 << left) - 1,
            _ => u64::MAX,
        }))
    }

    pub fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }

    pub fn put(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    pub fn take(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }

    pub fn count(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn iter(self) -> impl Iterator<Item = usize> {
        let words = self.0.into_iter().enumerate();
        words.flat_map(|(at, mut word)| {
            std::iter::from_fn(move || {
                let next = 64 * at + word.trailing_zeros() as usize;
                (word != 0).then(|| {
                    word &= word - 1;
                    next
                })
            })
        })
    }
}
