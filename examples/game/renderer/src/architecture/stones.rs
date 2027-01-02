//! The skin of the pieces that a wall or a cottage is built of. Each stone is
//! one smooth surface around its voxels, never their faces: corners go round,
//! courses waver, and what broke off leaves a rough face. Timber is straight
//! and has edges. Mortar is a second skin around all stones, set back into the
//! joints. From afar a whole piece is only the sides that one sees. All that is
//! not rough is `dressed`.
use distributed_game_world::masonry::{
    turned, Frame, Hall, Loose, Material, Piece, Plan, Seat, CELL, V3,
};
use game_sim::grid::hash32;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) mod dressed;
pub(crate) mod litter;

/// For the shader a face that looked into a hall and is under the sky now. Down to
/// -1 it is as dark as a hall that one looks into from the street.
const OPEN: f32 = -0.6;

/// What a surface is of, in `Skin::uv1`.
const MORTAR: f32 = 2.;
fn kind(seat: &Seat) -> f32 {
    match seat.material {
        Material::Granite => 0.,
        Material::Sandstone => 1. + 32. * f32::from(seat.paint),
        _ => 3.,
    }
}

/// Whether something was laid by eye, of voxels as large as [`CELL`].
fn rough(seat: &Seat) -> bool {
    use Material::*;
    matches!(seat.material, Sandstone | Granite | Oak)
        && (0..3)
            .all(|k| seat.size[k] == MM * i16::from(seat.grid[k]) && seat.at[k].rem_euclid(MM) == 0)
}
const MM: i16 = (CELL * 1e3) as i16;

/// Whether it lies in mortar that is drawn.
fn rubble(seat: &Seat) -> bool {
    rough(seat) && seat.material != Material::Oak
}

/// Where a rough piece begins on its lattice and how large it is, in cells.
fn spans(seat: &Seat) -> [[i32; 3]; 2] {
    [
        seat.at.map(|v| i32::from(v.div_euclid(MM))),
        seat.grid.map(i32::from),
    ]
}

/// The cell of the lattice that a voxel of a rough piece is in.
fn cell_of(seat: &Seat, i: usize) -> [i32; 3] {
    let ([at, _], v) = (spans(seat), seat.voxel(i));
    std::array::from_fn(|k| at[k] + i32::from(v[k]))
}

/// How far a face stands back from its cells, and by how much more its edges
/// do (m).
struct Cut {
    face: f32,
    edge: f32,
    /// How much that differs from corner to corner: 0 is not at all.
    split: f32,
    /// Edges that broke, and how far a broken face strays.
    torn: f32,
    rough: f32,
    /// How much it wavers.
    loose: f32,
    /// Its faces meet in an edge.
    sharp: bool,
}
const STONE: Cut = Cut {
    face: 0.002,
    edge: 0.020,
    split: 0.9,
    torn: 0.052,
    rough: 0.013,
    loose: 1.,
    sharp: false,
};
/// It shows only where two stones leave a gap.
const FILL: Cut = Cut {
    face: 0.014,
    edge: 0.024,
    split: 0.,
    torn: 0.052,
    rough: 0.004,
    loose: 1.,
    sharp: false,
};
const TIMBER: Cut = Cut {
    face: 0.003,
    edge: 0.005,
    split: 0.,
    torn: 0.030,
    rough: 0.016,
    loose: 0.22,
    sharp: true,
};

/// How far a face stands back where a chip came out of it (m). It stays in
/// front of the mortar.
const CHIP: f32 = 0.018;

/// What is drawn as one, in cells along the first two axes of a lattice.
const PART: i32 = 32;
/// The same for what is dressed, in metres of its room.
const BAY: f32 = 3.;
/// Which lattice, and which part of it. What is dressed has none, but has a
/// height.
pub(crate) type Place = (u16, i32, i32, i32);
const DRESSED: u16 = u16::MAX;
/// Glass is dressed too, but drawn after all that one sees through it.
pub(crate) const CLEAR: u16 = u16::MAX - 1;

/// The part that a piece is drawn in.
pub(crate) fn part_of(plan: &Plan, seat: &Seat) -> Place {
    if rough(seat) {
        let [x, y, _] = spans(seat)[0].map(|v| v.div_euclid(PART));
        return (seat.frame, x, y, 0);
    }
    let [lo, hi] = plan.box_of(seat);
    let [x, y, z] = [0, 1, 2].map(|k| (0.5 * (lo[k] + hi[k]) / BAY).floor() as i32);
    let first = if seat.is_clear() { CLEAR } else { DRESSED };
    (first, x, y, z)
}

/// From how far away a part is seen, and so how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd)]
pub(crate) enum Range {
    Near,
    /// Whole stones are blocks with rounded edges, and what is dressed has none.
    Far,
    /// All that is whole is flat sides.
    Distant,
}

/// From how far away nobody can tell a shape from the finer one (m), and how much
/// closer one has to come for that.
const FAR: f32 = 12.;
const DISTANT: f32 = 22.;
const BACK: f32 = 2.;

impl Range {
    /// The one from which an eye at x, up and y sees something, after this one.
    pub fn next(self, area: Area, [x, up, y]: V3) -> Self {
        let [lo, hi] = area;
        let beside = |k: usize, v: f32| (lo[k] - v).max(v - hi[k]).max(0.);
        let far = beside(0, x).hypot(beside(1, y)).hypot(up);
        let beyond = |from: f32, range: Self| far > if self >= range { from - BACK } else { from };
        if beyond(DISTANT, Self::Distant) {
            Self::Distant
        } else if beyond(FAR, Self::Far) {
            Self::Far
        } else {
            Self::Near
        }
    }
}

/// The lowest and highest x and y of something in a room.
pub(crate) type Area = [[f32; 2]; 2];

/// The area around two of them.
pub(crate) fn around([a, b]: Area, [p, q]: Area) -> Area {
    let end = |k: usize| [a[k].min(p[k]), b[k].max(q[k])];
    let [x, y] = [end(0), end(1)];
    [[x[0], y[0]], [x[1], y[1]]]
}

/// All parts of something, with those that have only mortar in them, and the area
/// of what shows in each.
pub(crate) fn parts(plan: &Plan) -> BTreeMap<Place, Area> {
    parts_of(plan, &plan.seats)
}

/// The same of some of its seats.
pub(crate) fn parts_of(plan: &Plan, seats: &[Seat]) -> BTreeMap<Place, Area> {
    let mut all = BTreeMap::new();
    for seat in seats {
        let mut places = BTreeSet::from([part_of(plan, seat)]);
        if rubble(seat) {
            let [at, size] = spans(seat);
            let ends = |k: usize| [at[k], at[k] + size[k] - 1].map(|v| v.div_euclid(PART));
            let [x, y] = [ends(0), ends(1)];
            places.extend(x.iter().flat_map(|&x| y.map(|y| (seat.frame, x, y, 0))));
        }
        let own = plan.box_of(seat).map(|[x, y, _]| [x, y]);
        for place in places {
            let area = all.entry(place).or_insert(own);
            *area = around(*area, own);
        }
    }
    all
}

/// How many stones and how much of a room (m, both ways together) are drawn as one.
/// A frame has time to make that many anew.
const MANY: usize = 250;
const WIDE: f32 = 12.;
/// A room with fewer stones is not worth four quarters.
const FEW: usize = 1500;

/// Parts that are drawn as one.
pub(crate) struct Group {
    pub places: Vec<Place>,
    pub area: Area,
    seats: usize,
}

/// Those in each quarter of the room if there are many, and apart from them those that light goes
/// through. Each draw costs the same however small it is, so parts beside each other
/// are put together.
pub(crate) fn quarters(plan: &Plan) -> Vec<Vec<Group>> {
    let mut seats = BTreeMap::<Place, usize>::new();
    for seat in &plan.seats {
        *seats.entry(part_of(plan, seat)).or_default() += 1;
    }
    let mut quarters = BTreeMap::<_, Vec<Group>>::new();
    for (place, area) in parts(plan) {
        let seats = seats.get(&place).copied().unwrap_or(0);
        let [lo, hi] = area;
        let side = [0, 1].map(|k| plan.seats.len() > FEW && lo[k] + hi[k] > 0.);
        let quarter = quarters.entry((place.0 == CLEAR, side)).or_default();
        let beside = quarter.iter_mut().find(|group| {
            let [from, to] = group.area;
            let meets = |k: usize| lo[k] <= to[k] + 0.1 && from[k] <= hi[k] + 0.1;
            let [from, to] = around(group.area, area);
            meets(0)
                && meets(1)
                && group.seats + seats <= MANY
                && to[0] - from[0] + to[1] - from[1] <= WIDE
        });
        if let Some(group) = beside {
            group.places.push(place);
            group.area = around(group.area, area);
            group.seats += seats;
        } else {
            let places = vec![place];
            quarter.push(Group {
                places,
                area,
                seats,
            });
        }
    }
    quarters.into_values().collect()
}

/// Which of `n` parts is next, of those that are `due`. The `last` one waits for
/// all others, so that a part which changes all the time does not hold them up.
pub(crate) fn turn(last: &mut usize, n: usize, due: impl Fn(usize) -> bool) -> Option<usize> {
    let next = (1..=n).map(|i| (*last + i) % n).find(|&i| due(i))?;
    *last = next;
    Some(next)
}

/// Whether what happens to a piece shows in a part: it is drawn there, or its
/// mortar is.
pub(crate) fn shows_in(plan: &Plan, seat: &Seat, place: Place) -> bool {
    let reaches = |k: usize, part: i32| {
        let [at, size] = spans(seat);
        at[k] <= (part + 1) * PART && at[k] + size[k] >= part * PART
    };
    part_of(plan, seat) == place
        || rubble(seat) && seat.frame == place.0 && reaches(0, place.1) && reaches(1, place.2)
}

/// A surface in a room's frame, x, up, y.
#[derive(Clone, Default)]
pub(crate) struct Skin {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    /// Where it was built, for its pattern: x and up, then y and the kind. Of
    /// timber, how far along it and twice across.
    ///
    /// What is dressed has its place on the piece there, from its middle along
    /// its longest, its second and its thinnest side (m), then material + 32 *
    /// paint + 8192 * the side that the face is across, from 1 on, or 4 on a
    /// break.
    pub uv: Vec<f32>,
    pub uv1: Vec<f32>,
    /// Half of what a dressed face measures along the other two sides (m), and which of
    /// its edges are bare.
    pub uv2: Vec<f32>,
    /// A number of the piece, how near an edge it is or how high in its room
    /// if it is dressed, how much its built face looks up or -1 inside of a
    /// house, and how fresh it broke.
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
}

/// How a surface looks.
struct Look<'a> {
    cut: &'static Cut,
    kind: f32,
    tone: f32,
    shift: V3,
    /// Along which axis its grain runs.
    grain: Option<usize>,
    /// Its lattice, and the halls: on that one it is out of the weather there.
    frame: u16,
    halls: &'a [Hall],
}

impl<'a> Look<'a> {
    fn of(plan: &'a Plan, piece: &Piece) -> Self {
        let seat = &plan.seats[usize::from(piece.seat)];
        let key = hash32(u32::from(piece.seat) ^ 0x51ed_270b);
        let oak = seat.material == Material::Oak;
        let mut shift = [0.; 3];
        if !oak {
            // No two stones are set equally deep.
            shift[usize::from(seat.size[0] >= seat.size[1])] = 0.016 * (unit(key ^ 1) - 0.5);
        }
        Self {
            cut: if oak { &TIMBER } else { &STONE },
            kind: kind(seat),
            tone: unit(key),
            shift,
            grain: oak.then_some(seat.long()),
            frame: seat.frame,
            halls: &plan.halls,
        }
    }

    /// What is between stones that lie around a piece.
    fn mortar(plan: &'a Plan, piece: &Piece) -> Self {
        Self {
            cut: &FILL,
            kind: MORTAR,
            tone: 0.5,
            shift: [0.; 3],
            grain: None,
            frame: piece.seat(plan).frame,
            halls: &plan.halls,
        }
    }
}

fn unit(key: u32) -> f32 {
    (hash32(key) >> 8) as f32 / 16_777_216.
}

fn cell_key([x, y, z]: [i32; 3], k: u32) -> u32 {
    (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ (z as u32).wrapping_mul(0xc2b2_ae3d)
        ^ k.wrapping_mul(0x27d4_eb2f)
}

/// Smooth wandering between -1 and 1 over a few cells, along each axis.
fn wander(p: V3, k: u32) -> V3 {
    let base = p.map(f32::floor);
    let f: V3 = std::array::from_fn(|a| {
        let t = p[a] - base[a];
        t * t * (3. - 2. * t)
    });
    let mut sum = [0.; 3];
    for corner in 0..8 {
        let side = |a: usize| corner >> a & 1;
        let at = std::array::from_fn(|a| base[a] as i32 + side(a));
        let weight = |a: usize| if side(a) == 1 { f[a] } else { 1. - f[a] };
        let weight = weight(0) * weight(1) * weight(2);
        let key = hash32(cell_key(at, k));
        for (a, sum) in sum.iter_mut().enumerate() {
            let roll = (key >> (10 * a) & 1023) as f32 / 1023.;
            *sum += weight * (2. * roll - 1.);
        }
    }
    sum
}

/// Where a corner of the lattice went when the masons laid their courses by
/// eye. It moves whole joints, so stones still fit.
fn laid(corner: [i32; 3], loose: f32) -> V3 {
    let p = corner.map(|v| v as f32);
    let slow = wander([p[0] / 9., p[1] / 9., p[2] / 7.], 0);
    let quick = wander(p.map(|v| v / 3.1), 3);
    let reach = [0.026, 0.020, 0.024];
    std::array::from_fn(|a| p[a] * CELL + loose * reach[a] * (0.62 * slow[a] + 0.38 * quick[a]))
}

/// What is in a cell of a lattice. The last two are solid.
type Cell = u8;
const EMPTY: Cell = 0;
/// It broke off.
const GONE: Cell = 1;
/// A chip out of a face, too small for a hole.
const DENT: Cell = 2;
const FULL: Cell = 3;

/// The cells from `lo` to `hi`, and one more on each side.
struct Grid {
    lo: [i32; 3],
    hi: [i32; 3],
    cells: Vec<Cell>,
}

impl Grid {
    fn new(lo: [i32; 3], hi: [i32; 3]) -> Self {
        let count: i32 = (0..3).map(|k| hi[k] - lo[k] + 2).product();
        Self {
            lo,
            hi,
            cells: vec![EMPTY; count as usize],
        }
    }

    fn number(&self, c: [i32; 3]) -> usize {
        let [x, y, z]: [i32; 3] = std::array::from_fn(|k| c[k] - self.lo[k] + 1);
        let [w, d] = [0, 1].map(|k| self.hi[k] - self.lo[k] + 2);
        (x + w * (y + d * z)) as usize
    }

    fn at(&self, c: [i32; 3]) -> Cell {
        self.cells[self.number(c)]
    }

    /// Put in what is left of a piece and what it lost. Where two parts of one
    /// stone meet, neither lost what the other has.
    fn lay(&mut self, seat: &Seat, piece: &Piece) {
        if piece.cells == seat.cells && piece.cells.count() == seat.volume() {
            // Interior cells of an unbroken block fill complete lattice
            // rows. FULL wins over both chips and previously removed cells.
            let [[x, y, z], [width, depth, height]] = spans(seat);
            for k in z..z + height {
                for j in y..y + depth {
                    let start = self.number([x, j, k]);
                    self.cells[start..start + width as usize].fill(FULL);
                }
            }
            return;
        }
        for i in seat.cells.iter() {
            let at = self.number(cell_of(seat, i));
            let now = if piece.cells.has(i) { FULL } else { GONE };
            self.cells[at] = now.max(self.cells[at]);
        }
    }

    /// All that is left of some pieces of one lattice.
    fn of(plan: &Plan, pieces: &[&Piece]) -> Self {
        let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
        let seat = |piece: &Piece| &plan.seats[usize::from(piece.seat)];
        for seat in pieces.iter().map(|p| seat(p)) {
            let [at, size] = spans(seat);
            for k in 0..3 {
                lo[k] = lo[k].min(at[k]);
                hi[k] = hi[k].max(at[k] + size[k]);
            }
        }
        let mut cells = Self::new(lo, hi);
        for piece in pieces {
            cells.lay(seat(piece), piece);
        }
        cells
    }

    /// Whether nobody sees the face of a cell toward the one next to it: both
    /// and all around the face are full.
    fn buries(&self, cell: [i32; 3], axis: usize, next: [i32; 3]) -> bool {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let full = |mut c: [i32; 3], i: i32| {
            c[a] += i % 3 - 1;
            c[b] += i / 3 - 1;
            self.at(c) == FULL
        };
        full(next, 4) && (0..9).all(|i| full(next, i) && full(cell, i))
    }

    /// Which way it is open around a corner.
    fn open(&self, corner: [i32; 3]) -> [i32; 3] {
        let mut out = [0; 3];
        for i in 0..8 {
            let side: [i32; 3] = std::array::from_fn(|k| i >> k & 1);
            let full = self.at(std::array::from_fn(|k| corner[k] + side[k] - 1)) >= DENT;
            for k in 0..3 {
                out[k] += if full {
                    1 - 2 * side[k]
                } else {
                    2 * side[k] - 1
                };
            }
        }
        out
    }

    /// Fill the chips.
    fn dent(&mut self, seat: &Seat) {
        for i in seat.cells.iter() {
            let cell = cell_of(seat, i);
            let full = |i: usize| {
                let mut next = cell;
                next[i / 2] += [1, -1][i % 2];
                self.at(next) == FULL
            };
            if self.at(cell) == GONE && (0..6).filter(|&i| full(i)).count() > 3 {
                let at = self.number(cell);
                self.cells[at] = DENT;
            }
        }
    }
}

/// Those that lie in mortar.
fn stones<'a>(plan: &Plan, pieces: &'a [Piece]) -> Vec<&'a Piece> {
    let stone = |p: &&Piece| rubble(p.seat(plan));
    pieces.iter().filter(stone).collect()
}

impl Skin {
    /// Put a surface around the solid cells, of those faces that are `shown`.
    fn wrap(
        &mut self,
        frame: &Frame,
        cells: &Grid,
        look: &Look,
        shown: impl Fn([i32; 3], usize, [i32; 3]) -> bool,
    ) {
        let (lo, hi) = (cells.lo, cells.hi);
        let mut vertices = vec![u32::MAX; cells.cells.len() * if look.cut.sharp { 6 } else { 1 }];
        let (first, from) = (self.positions.len() / 3, self.indices.len());
        for z in lo[2]..hi[2] {
            for y in lo[1]..hi[1] {
                for x in lo[0]..hi[0] {
                    let cell = [x, y, z];
                    if cells.at(cell) < DENT {
                        continue;
                    }
                    for axis in 0..3 {
                        for side in [0, 1] {
                            let mut next = cell;
                            next[axis] += 2 * side - 1;
                            if cells.at(next) >= DENT || !shown(cell, axis, next) {
                                continue;
                            }
                            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                            let corners = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[i, j]| {
                                let mut c = cell;
                                c[axis] += side;
                                c[a] += i;
                                c[b] += j;
                                let face = if look.cut.sharp {
                                    2 * axis + side as usize
                                } else {
                                    0
                                };
                                let place = cells.number(c) + cells.cells.len() * face;
                                if vertices[place] == u32::MAX {
                                    vertices[place] = self.corner(frame, c, cells, look);
                                }
                                vertices[place]
                            });
                            self.face(corners, side == 1);
                        }
                    }
                }
            }
        }
        self.smooth(first, from);
    }

    /// One face, from its first corner around.
    fn face(&mut self, [p, q, r, s]: [u32; 4], far: bool) {
        // Seen from outside it turns left in x, up, y, which swaps two axes of
        // the lattice.
        self.indices.extend(if far {
            [s, r, q, s, q, p]
        } else {
            [p, q, r, p, r, s]
        });
    }

    /// Which way the surface looks at the corners from `first` on, whose faces
    /// begin at index `from`.
    fn smooth(&mut self, first: usize, from: usize) {
        let mut sums: Vec<V3> = vec![[0.; 3]; self.positions.len() / 3 - first];
        let at = |i: u32| -> V3 {
            let i = 3 * i as usize;
            [
                self.positions[i],
                self.positions[i + 1],
                self.positions[i + 2],
            ]
        };
        for &[a, b, c] in self.indices[from..].as_chunks::<3>().0 {
            let [p, q, r] = [a, b, c].map(at);
            let u: V3 = std::array::from_fn(|k| q[k] - p[k]);
            let v: V3 = std::array::from_fn(|k| r[k] - p[k]);
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for i in [a, b, c] {
                for (sum, n) in sums[i as usize - first].iter_mut().zip(n) {
                    *sum += n;
                }
            }
        }
        for (i, sum) in sums.into_iter().enumerate() {
            let far = sum.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
            self.normals.extend(sum.map(|v| v / far));
            let up = &mut self.colors[4 * (first + i) + 2];
            if *up == 0. {
                *up = (sum[1] / far).max(0.);
            }
        }
    }

    /// A corner of the lattice on the surface around solid cells: its number.
    fn corner(&mut self, frame: &Frame, corner: [i32; 3], cells: &Grid, look: &Look) -> u32 {
        let cut = look.cut;
        let number = self.positions.len() as u32 / 3;
        let mut inside = 0;
        let (mut torn, mut dent) = (0, false);
        for i in 0..8 {
            let cell = cells.at(std::array::from_fn(|k| corner[k] + (i >> k & 1) - 1));
            inside += i32::from(cell >= DENT);
            torn += i32::from(cell == GONE);
            dent |= cell == DENT;
        }
        let out = cells.open(corner);
        // Above 0 where the surface bends away, below 0 in a nook.
        let bend = (4 - inside) as f32 / 4.;
        let fresh = torn as f32 / (8 - inside).max(1) as f32;
        let (fresh, dent) = if dent {
            (fresh.max(0.5), CHIP)
        } else {
            (fresh, 0.)
        };
        // A corner of a break that goes further than its cell folds the surface.
        let (edge, split) = if torn > 0 {
            (cut.torn, 0.25 * cut.split)
        } else {
            (cut.edge, cut.split)
        };
        let mut at = laid(corner, cut.loose);
        for k in 0..3 {
            let stray = 2. * unit(cell_key(corner, 11 + k as u32)) - 1.;
            // Two stones at one joint were split by different blows.
            let blow = 2. * unit(cell_key(corner, 17 + k as u32) ^ look.tone.to_bits()) - 1.;
            let back = cut.face + edge * bend * (1. + split * blow) + dent;
            // Wood leaves splinters.
            let long = if look.grain == Some(k) { 5. } else { 1. };
            at[k] += look.shift[k] - f32::from(out[k].signum() as i8) * back
                + cut.rough * long * fresh * stray;
        }
        let [x, y, z] = frame.place(at);
        self.positions.extend([x, z, y]);
        let [a, b, c] = match look.grain {
            Some(k) => [at[k], at[(k + 1) % 3], at[(k + 2) % 3]],
            None => [x, z, y],
        };
        self.uv.extend([a, b]);
        self.uv1.extend([c, look.kind]);
        self.uv2.extend([0.; 2]);
        // The faces of its walls are in it as well.
        let within = |hall: &Hall| {
            let near = |k: usize| f32::from(hall.from[k] + hall.to[k]) * 5e-4 - at[k];
            hall.frame == look.frame
                && hall.holds(std::array::from_fn(|k| match k {
                    2 => at[k],
                    _ => at[k] + near(k).signum() * near(k).abs().min(0.05),
                }))
        };
        let inside = look.halls.iter().any(within);
        let up = if inside { -1. } else { 0. };
        self.colors
            .extend([look.tone, bend.abs().min(1.), up, fresh]);
        number
    }

    /// A single piece, or what is left of it, among the stones around it.
    fn stone(&mut self, plan: &Plan, piece: &Piece, around: Option<&Grid>) {
        let seat = &plan.seats[usize::from(piece.seat)];
        let oak = seat.material == Material::Oak;
        let mut cells = Grid::of(plan, &[piece]);
        if piece.cells != seat.cells {
            cells.dent(seat);
        }
        let around = around.filter(|_| !oak);
        let look = Look::of(plan, piece);
        self.wrap(plan.frame(piece), &cells, &look, |cell, axis, next| {
            around.is_none_or(|a| !a.buries(cell, axis, next))
        });
    }

    /// The same of a whole block, for those who are far away: only its sides,
    /// and mortar behind them.
    fn block(&mut self, plan: &Plan, piece: &Piece, around: Option<&Grid>) {
        let oak = plan.seats[usize::from(piece.seat)].material == Material::Oak;
        let look = Look::of(plan, piece);
        let cells = Grid::of(plan, &[piece]);
        if let Some(around) = around.filter(|_| !oak) {
            self.sides(plan, piece, around, &cells, &look, true);
            let mortar = Look::mortar(plan, piece);
            self.sides(plan, piece, around, around, &mortar, false);
        } else {
            self.sides(plan, piece, &cells, &cells, &look, true);
        }
    }

    /// The sides of a whole block that nothing `around` it covers, on the
    /// surface of `cells`, divided at some `lines` across.
    fn sides(
        &mut self,
        plan: &Plan,
        piece: &Piece,
        around: &Grid,
        cells: &Grid,
        look: &Look,
        rim: bool,
    ) {
        // Mortar needs only the endpoints. Keep a cell of relief along
        // each exposed edge of a block, without allocating per face.
        let lines = |n: i32| match (rim, n) {
            (false, _) | (_, 1) => ([0, n, 0, 0], 2),
            (_, 2) => ([0, 1, 2, 0], 3),
            _ => ([0, 1, n - 1, n], 4),
        };
        let seat = &plan.seats[usize::from(piece.seat)];
        let [lo, size] = spans(seat);
        for (axis, side) in [0, 1, 2].into_iter().flat_map(|k| [(k, 0), (k, 1)]) {
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let at = |i: i32, j: i32| {
                let mut c = lo;
                c[axis] += side * size[axis];
                c[a] += i;
                c[b] += j;
                c
            };
            let open = |i: i32| {
                let mut next = at(i % size[a], i / size[a]);
                next[axis] += side - 1;
                around.at(next) != FULL
            };
            if !(0..size[a] * size[b]).any(open) {
                continue;
            }
            let (across, columns) = lines(size[a]);
            let (along, rows) = lines(size[b]);
            let first = self.positions.len() as u32 / 3;
            for &j in &along[..rows] {
                for &i in &across[..columns] {
                    let c = at(i, j);
                    let number = self.corner(plan.frame(piece), c, cells, look) as usize;
                    let mut way = cells.open(c).map(|v| v as f32);
                    if look.cut.sharp {
                        way = [0.; 3];
                        way[axis] = (2 * side - 1) as f32;
                    }
                    let far = way.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
                    let [x, y, up] = turned(plan.frame(piece).turn, way.map(|v| v / far));
                    self.normals.extend([x, up, y]);
                    let color = &mut self.colors[4 * number + 2];
                    if *color == 0. {
                        *color = up.max(0.);
                    }
                }
            }
            let row = columns as u32;
            for j in 1..rows as u32 {
                for i in 1..row {
                    let q = first + j * row + i;
                    self.face([q - row - 1, q - row, q, q - 1], side == 1);
                }
            }
        }
    }

    /// Soot of the fires on all that is in a room, for the shader: so much less
    /// than -1.
    pub fn blacken(&mut self, plan: &Plan) {
        let fires = plan.fires(&plan.seats);
        let corners = self.positions.as_chunks::<3>().0.iter();
        for (&[x, up, y], color) in corners.zip(self.colors.as_chunks_mut::<4>().0) {
            let soot = |&([a, b, c], reach): &(V3, f32)| {
                let high = up - c;
                let far = (x - a).hypot(y - b) - reach;
                let part = 1.6 - 1.1 * far / (0.3 + 0.4 * high.max(0.));
                // It rises: little of it gets on what the fire stands on.
                part.clamp(0., 1.) * (1.4 - 0.8 * high).min(1.5 + 4. * high).clamp(0., 1.)
            };
            if color[2] == -1. {
                color[2] -= fires.iter().map(soot).fold(0., f32::max);
            }
        }
    }

    /// Pieces that hold together, where they were built.
    pub fn cluster(plan: &Plan, pieces: &[Piece]) -> Self {
        let mut skin = Self::default();
        let seats: Vec<_> = pieces.iter().map(|p| p.seat).collect();
        for piece in pieces {
            if rough(piece.seat(plan)) {
                skin.stone(plan, piece, None);
            } else {
                skin.dress(plan, piece, false, &seats, |_, _| false);
            }
        }
        let stones = stones(plan, pieces);
        if let [first, _, ..] = stones[..] {
            let cells = Grid::of(plan, &stones);
            let look = Look::mortar(plan, first);
            skin.wrap(plan.frame(first), &cells, &look, |_, _, _| true);
        }
        skin.blacken(plan);
        skin
    }

    /// Out of the hall that some of it faced: it looks the same, but the sky shines
    /// on it.
    pub fn leave_hall(&mut self) {
        let looks_in = self.colors.iter_mut().skip(2).step_by(4);
        looks_in.for_each(|up| *up = up.max(OPEN));
    }

    /// A part of what stands, for those who are in some range. All parts together
    /// are the whole. `beside` has for each seat those that touch it.
    pub fn add_part(
        &mut self,
        plan: &Plan,
        beside: &[Vec<u16>],
        pieces: &[Piece],
        place: Place,
        range: Range,
    ) {
        let (far, distant) = (range > Range::Near, range == Range::Distant);
        let seat = |p: &Piece| p.seat(plan);
        let is_whole = |p: &Piece| p.cells.count() == seat(p).volume();
        let own = pieces.iter().filter(|p| part_of(plan, seat(p)) == place);
        if place.0 >= CLEAR {
            let mut whole = vec![false; plan.seats.len()];
            for piece in pieces.iter().filter(|p| is_whole(p)) {
                whole[usize::from(piece.seat)] = true;
            }
            for piece in own {
                let near = &beside[usize::from(piece.seat)];
                let buries = |axis: usize, side: u8| {
                    dressed::buried(plan, seat(piece), near, &whole, axis, side)
                };
                if !far || !self.outline(plan, piece, distant, near, buries) {
                    self.dress(plan, piece, distant, near, buries);
                }
            }
            return;
        }
        let block = |p: &Piece| far && is_whole(p);
        // What is next to a stone hides its side, and mortar needs it as well.
        let mut near = stones(plan, pieces);
        near.retain(|p| shows_in(plan, seat(p), place));
        let cells = near.first().map(|_| Grid::of(plan, &near));
        for piece in own {
            if distant && self.slab(plan, piece, cells.as_ref()) {
                continue;
            }
            if block(piece) {
                self.block(plan, piece, cells.as_ref());
            } else {
                self.stone(plan, piece, cells.as_ref());
            }
        }
        if let (Some(first), Some(cells)) = (near.first(), &cells) {
            // At full detail the occupancy grid is already the mortar
            // mask. In the distance intact blocks supply their own mortar.
            let mut damaged = None;
            if far {
                let bare = |p: &&&Piece| !(block(p) || distant && p.cells == seat(p).cells);
                for piece in near.iter().filter(bare) {
                    damaged
                        .get_or_insert_with(|| Grid::new(cells.lo, cells.hi))
                        .lay(seat(piece), piece);
                }
                if damaged.is_none() {
                    return;
                }
            }
            let bare = damaged.as_ref().unwrap_or(cells);
            let look = Look::mortar(plan, first);
            self.wrap(plan.frame(first), cells, &look, |cell, _, _| {
                let [x, y, _] = cell.map(|v| v.div_euclid(PART));
                (x, y) == (place.1, place.2) && bare.at(cell) == FULL
            });
        }
    }

    /// Add another one.
    #[cfg(target_arch = "wasm32")]
    pub fn join(&mut self, other: &Self) {
        let first = (self.positions.len() / 3) as u32;
        self.positions.extend(&other.positions);
        self.normals.extend(&other.normals);
        self.uv.extend(&other.uv);
        self.uv1.extend(&other.uv1);
        self.uv2.extend(&other.uv2);
        self.colors.extend(&other.colors);
        self.indices.extend(other.indices.iter().map(|i| i + first));
    }
}

/// How to place a shape that was built around `center` and lies elsewhere now:
/// it turns about its middle. What is drawn swaps two axes, and so turns the
/// other way.
pub fn pose(center: V3, lies: &Loose) -> (V3, [f32; 4]) {
    let off = turned(lies.turn, center);
    let [x, y, up]: V3 = std::array::from_fn(|k| lies.at[k] - off[k]);
    let [i, j, k, w] = lies.turn;
    ([x, up, y], [-i, -k, -j, w])
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_game_world::masonry::{
        center, cottage::cottage, wall::wall, Building, Cells, Form, House, Seat, CELL, DRUM,
        FLUTE, LATHED,
    };
    use std::collections::HashMap;

    fn plan() -> Plan {
        wall(4, [120, 41], Frame::level([-4.2, -0.28, -0.2]))
    }

    /// The volume that a closed surface holds, which is negative if it is
    /// inside out. Seen from the middle of a room, a small stone would be less
    /// than what rounding takes.
    fn volume(skin: &Skin) -> f32 {
        let p = skin.positions.as_chunks::<3>().0;
        let from = |i: u32| -> V3 { std::array::from_fn(|k| p[i as usize][k] - p[0][k]) };
        let six: f32 = skin
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(from);
                a[0] * (b[1] * c[2] - b[2] * c[1])
                    + a[1] * (b[2] * c[0] - b[0] * c[2])
                    + a[2] * (b[0] * c[1] - b[1] * c[0])
            })
            .sum();
        six / 6.
    }

    #[test]
    fn whole_rows_fill_exactly_the_same_cells_as_individual_voxels() {
        let seat = Seat::rough([-4, 3, -1], [3, 2, 2], Material::Granite);
        let piece = Piece {
            seat: 0,
            cells: seat.cells,
        };
        let mut grid = Grid::new([-4, 3, -1], [-1, 5, 1]);
        let mut expected = Grid::new(grid.lo, grid.hi);
        for i in seat.cells.iter() {
            let at = expected.number(cell_of(&seat, i));
            expected.cells[at] = FULL;
        }
        grid.lay(&seat, &piece);
        assert_eq!(grid.cells, expected.cells);
    }

    /// Which edges of the first seat's side that looks this way are bare.
    fn marks(plan: &Plan) -> impl Fn(V3) -> Vec<[f32; 2]> {
        let mut skin = Skin::default();
        let first = plan.whole(0);
        skin.dress(plan, &first, true, &plan.neighbours()[0], |_, _| false);
        move |out| {
            let normals = skin.normals.as_chunks::<3>().0.iter();
            let faces = normals.zip(skin.uv2.as_chunks::<2>().0);
            let mut on: Vec<_> = faces
                .filter(|(n, _)| (0..3).all(|k| (n[k] - out[k]).abs() < 0.01))
                .map(|(_, uv2)| uv2.map(|v| (v / 128.).floor()))
                .collect();
            on.dedup();
            on
        }
    }

    #[test]
    fn a_face_is_bare_where_no_stone_was_laid_beside_it() {
        // Two steps: the upper one stands on the back of the lower ones.
        let block = |at, size| Seat::new(at, size, Material::Limestone);
        let plan = Plan {
            frames: vec![Frame::level([0.; 3])],
            ground: vec![0],
            seats: vec![
                block([0, 0, 0], [800, 600, 200]),
                block([800, 0, 0], [800, 600, 200]),
                block([0, 300, 200], [1600, 300, 200]),
            ],
            halls: Vec::new(),
        };
        let marks = marks(&plan);
        // Mesh axes are x, up and y. Along x the next one is at the upper end only.
        let (left, front) = (1., 1.);
        assert_eq!(marks([0., 1., 0.]), [[left, front + 2.]], "its tread");
        // The upper step is not flush with its front, so nothing is laid on that edge.
        let (below, above) = (1., 2.);
        assert_eq!(marks([0., 0., -1.]), [[left, below + above]], "its front");
        assert_eq!(marks([0., 0., 1.]), [[left, below]], "its back");
        assert_eq!(marks([-1., 0., 0.]), [[3., below]], "its end");
    }

    #[test]
    fn thin_sheets_have_a_seam_between_them() {
        let sheet = |x| Seat::new([x, 0, 0], [800, 600, 9], Material::Plywood);
        let plan = Plan {
            frames: vec![Frame::level([0.; 3])],
            ground: vec![0],
            seats: vec![sheet(0), sheet(800)],
            halls: Vec::new(),
        };
        let marks = marks(&plan);
        assert_eq!(marks([0., 1., 0.]), [[1., 3.]], "its top");
        assert_eq!(marks([0., -1., 0.]), [[1., 3.]], "its underside");
    }

    #[test]
    fn a_stone_is_closed_and_fills_its_seat() {
        let plan = plan();
        for seat in 0..plan.seats.len() as u16 {
            let piece = plan.whole(seat);
            let skin = Skin::cluster(&plan, &[piece]);
            let mut edges = HashMap::new();
            for t in skin.indices.as_chunks::<3>().0 {
                for k in 0..3 {
                    *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
                }
            }
            assert!(edges
                .iter()
                .all(|(&(a, b), &n)| n == 1 && edges.contains_key(&(b, a))));
            let full = piece.cells.count() as f32 * CELL.powi(3);
            let share = volume(&skin) / full;
            assert!((0.72..1.02).contains(&share), "{share}");
        }
    }

    #[test]
    fn a_chip_leaves_a_dent_and_no_hole() {
        let plan = plan();
        let mut piece = plan.whole(40);
        let whole = Skin::cluster(&plan, &[piece]);
        // Out of the middle of the face at the front.
        let seat = &plan.seats[40];
        let [x, _, z] = seat.grid.map(usize::from);
        let front = |i: &usize| {
            let [a, b, c] = seat.voxel(*i).map(usize::from);
            b == 0 && a == x / 2 && c == z / 2
        };
        let chip = piece.cells.iter().find(front).expect("a face");
        piece.cells.take(chip);
        let chipped = Skin::cluster(&plan, &[piece]);
        assert_eq!(whole.indices, chipped.indices);
        let points = whole.positions.as_chunks::<3>().0.iter();
        let deep = points
            .zip(chipped.positions.as_chunks::<3>().0)
            .map(|(a, b)| (b[2] - a[2]).abs())
            .fold(0., f32::max);
        assert!((0.01..0.03).contains(&deep), "{deep}");
        assert!(chipped.colors.as_chunks::<4>().0.iter().any(|c| c[3] > 0.4));
    }

    #[test]
    fn a_broken_stone_shows_a_fresh_face() {
        let plan = plan();
        let seat = 40;
        let mut piece = plan.whole(seat);
        let whole = Skin::cluster(&plan, &[piece]);
        assert!(whole.colors.as_chunks::<4>().0.iter().all(|c| c[3] == 0.));
        let n = plan.seats[usize::from(seat)].volume();
        piece.cells = Cells::full(n / 2);
        let half = Skin::cluster(&plan, &[piece]);
        assert!(half.colors.as_chunks::<4>().0.iter().any(|c| c[3] > 0.9));
        assert!(volume(&half) < 0.65 * volume(&whole));
    }

    fn closed(skin: &Skin) -> bool {
        // By place: a dressed piece has corners of its own for each side. Two of
        // them at one place may differ by a hair, and round apart.
        let mut known = HashMap::new();
        let mut place = |(i, p): (usize, &V3)| {
            let near: [[i32; 3]; 8] = std::array::from_fn(|n| {
                std::array::from_fn(|k| (p[k] * 1e4 + 0.6 * (n >> k & 1) as f32).round() as i32)
            });
            let same = near.iter().find_map(|key| known.get(key).copied());
            let same = same.unwrap_or(i);
            known.extend(near.map(|key| (key, same)));
            same
        };
        let corners = skin.positions.as_chunks::<3>().0.iter().enumerate();
        let at: Vec<_> = corners.map(&mut place).collect();
        let mut edges = HashMap::new();
        for t in skin.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let [a, b] = [t[k], t[(k + 1) % 3]].map(|i| at[i as usize]);
                *edges.entry((a, b)).or_insert(0) += 1;
                *edges.entry((b, a)).or_insert(0) -= 1;
            }
        }
        edges.values().all(|&n| n == 0)
    }

    #[test]
    fn what_is_dressed_is_closed_and_as_large_as_it_is_heavy() {
        for what in Building::ALL {
            let plan = what.plan(3, Frame::level([1., 2., 0.3]));
            let dressed = |s: &&u16| !rough(&plan.seats[usize::from(**s)]);
            let seats: Vec<_> = (0..plan.seats.len() as u16).collect();
            for &seat in seats.iter().filter(dressed).step_by(7) {
                let mut piece = plan.whole(seat);
                let it = &plan.seats[usize::from(seat)];
                // What a voxel holds, bent as it is: the top of a lamp shade is
                // less than half of it, although its voxels weigh the same.
                // Of what is rolled a voxel is only partly steel.
                let steel = match it.form {
                    Form::Rolled(_) => it.form.fills(),
                    _ => 1.,
                };
                // What is turned is not as thick at the middle of one as on average.
                const SLICES: usize = 8;
                let slice = |i: usize, n: usize| {
                    let mut middle = it.voxel(i).map(|v| f32::from(v) + 0.5);
                    middle[2] += (n as f32 + 0.5) / SLICES as f32 - 0.5;
                    let [a, b, c] = [0, 1, 2].map(|k| {
                        let [p, q] = [-0.5, 0.5].map(|by| {
                            let mut at = middle;
                            at[k] += if k == 2 { by / SLICES as f32 } else { by };
                            it.point(at)
                        });
                        V3::from(std::array::from_fn(|i| q[i] - p[i]))
                    });
                    (a[0] * (b[1] * c[2] - b[2] * c[1])
                        + a[1] * (b[2] * c[0] - b[0] * c[2])
                        + a[2] * (b[0] * c[1] - b[1] * c[0]))
                        .abs()
                };
                let holds = |i: usize| (0..SLICES).map(|n| slice(i, n)).sum::<f32>() * steel;
                let mut before = f32::MAX;
                for round in 0..3 {
                    let skin = Skin::cluster(&plan, &[piece]);
                    let is = volume(&skin);
                    // Some stones of a vault are built with a corner cut off.
                    let whole = piece.cells.count() == it.volume();
                    // The wall of a pot is a quarter of it.
                    let full = if it.is_hollow() { 4. } else { 1. };
                    let should = if whole {
                        full * piece.mass(&plan) / it.material.traits().density
                    } else {
                        piece.cells.iter().map(holds).sum()
                    };
                    assert!(closed(&skin), "{what:?} {seat} {round}");
                    // A coat of plaster goes on over its joints, 2 mm on each side.
                    let coat = match (it.material, it.paint) {
                        (Material::Plasterboard, LATHED) => {
                            let mut size = it.size.map(f32::from);
                            size.sort_by(f32::total_cmp);
                            size[1..].iter().map(|v| (v + 4.) / v).product()
                        }
                        _ => 1.,
                    };
                    let share = is / (should * coat);
                    // Its grooves take 15 % of a thin row of pegs.
                    let bars = matches!(plan.seats[usize::from(seat)].form, Form::Bars(_));
                    // A ruin was built with stones that had broken long ago.
                    let broken = round.max(usize::from(2 * piece.cells.count() < it.volume()));
                    let least = match piece.cells.count() {
                        // All corners of a lone voxel are off, as at the top of a gable.
                        1 => 0.15,
                        _ => [0.9, 0.5, 0.4][broken] - if bars { 0.1 } else { 0. },
                    };
                    assert!(
                        (least..1.06).contains(&share),
                        "{what:?} {seat} {round}: {share}"
                    );
                    assert!(is < before);
                    let far = skin.normals.as_chunks::<3>().0.iter();
                    let mut far = far.map(|n| n.iter().map(|v| v * v).sum::<f32>());
                    assert!(far.all(|v| (v - 1.).abs() < 1e-3));
                    before = is;
                    let n = it.volume();
                    if n < 6 {
                        break;
                    }
                    // A corner, then the half of it.
                    let gone = if round == 0 { n / 6 } else { n / 2 };
                    let had = piece.cells.count();
                    (0..gone).for_each(|i| piece.cells.take(i));
                    // A board cut along a roof may have been no larger than that,
                    // or had nothing there.
                    if [0, had].contains(&piece.cells.count()) {
                        break;
                    }
                }
            }
        }
    }

    /// A drum of a column, as wide everywhere.
    fn drum(flutes: u8) -> (Plan, Piece) {
        let mut plan = Plan::new(Frame::level([0.; 3]));
        let form = Form::Round {
            profile: &DRUM,
            flutes,
        };
        let seat = Seat::new([0; 3], [800, 800, 500], Material::Marble);
        plan.seats.push(seat.form(form));
        let piece = plan.whole(0);
        (plan, piece)
    }

    /// How far from its axis a drum reaches, and which way it looks there, for
    /// each corner of its mantle. Heights are second in a skin.
    fn mantle(skin: &Skin) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
        let p = skin.positions.as_chunks::<3>().0.iter();
        p.zip(skin.normals.as_chunks::<3>().0)
            .filter(|(_, n)| n[1].abs() < 0.5)
            .map(|(p, n)| ([p[0] - 0.4, p[2] - 0.4], [n[0], n[2]]))
    }

    #[test]
    fn what_is_round_has_no_corners_in_its_outline() {
        let (plan, piece) = drum(0);
        let skin = Skin::cluster(&plan, &[piece]);
        let p = skin.positions.as_chunks::<3>().0;
        for t in skin.indices.as_chunks::<3>().0 {
            let mantle = t.iter().all(|&i| {
                let i = 3 * i as usize + 1;
                skin.normals[i].abs() < 0.5
            });
            for k in 0..3 {
                let [a, b] = [t[k], t[(k + 1) % 3]].map(|i| p[i as usize]);
                let middle = [0, 2].map(|k| 0.5 * (a[k] + b[k]) - 0.4);
                let short = 0.4 - middle[0].hypot(middle[1]);
                // Less than what one sees from two metres away.
                assert!(!mantle || short < 0.6e-3, "{short}");
            }
        }
        for (p, n) in mantle(&skin) {
            assert!((p[0] * n[0] + p[1] * n[1]) / p[0].hypot(p[1]) > 0.999);
        }
    }

    #[test]
    fn what_is_left_of_a_drum_keeps_its_flutes() {
        let (plan, mut piece) = drum(20);
        let whole = Skin::cluster(&plan, &[piece]);
        let far = |skin: &Skin| -> Vec<_> { mantle(skin).map(|(p, _)| p).collect() };
        let deep = far(&whole)
            .iter()
            .map(|p| p[0].hypot(p[1]))
            .fold(1., f32::min);
        assert!((0.4 * (1. - FLUTE) - deep).abs() < 1e-3, "{deep}");
        // Everything on one side of it.
        let seat = plan.seats[0];
        for i in (0..seat.volume()).filter(|&i| seat.middle(i)[0] > 0.45) {
            piece.cells.take(i);
        }
        let half = Skin::cluster(&plan, &[piece]);
        assert!(closed(&half));
        let left = far(&half);
        for p in far(&whole).iter().filter(|p| p[0] < -0.1) {
            let near = |q: &[f32; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-4;
            assert!(left.iter().any(near), "{p:?}");
        }
    }

    #[test]
    fn a_fluted_piece_keeps_its_paint() {
        let (mut plan, piece) = drum(20);
        for (paint, seen) in [(0, 20.), (10, 10.)] {
            plan.seats[0].paint = paint;
            let skin = Skin::cluster(&plan, &[piece]);
            for code in skin.uv1.as_chunks::<2>().0.iter().map(|uv| uv[1] % 8192.) {
                assert_eq!((code / 32.).floor(), seen);
            }
        }
    }

    #[test]
    fn a_break_that_runs_aslant_has_no_steps() {
        let mut plan = Plan::new(Frame::level([0.; 3]));
        let seat = Seat::new([0; 3], [1200, 1200, 200], Material::Marble);
        plan.seats.push(seat);
        let mut piece = plan.whole(0);
        let n = u32::from(seat.grid[0]);
        assert!(n > 6 && seat.grid[0] == seat.grid[1]);
        let past = |i: &usize| {
            let [x, y, _] = seat.voxel(*i).map(u32::from);
            x + y >= n
        };
        for i in (0..seat.volume()).filter(past) {
            piece.cells.take(i);
        }
        let skin = Skin::cluster(&plan, &[piece]);
        assert!(closed(&skin));
        // In voxels past the middle of the steps, for the edge on both faces. The
        // last step on each end has no other beyond it.
        let voxel = 1.2 / n as f32;
        let edge = skin.positions.as_chunks::<3>().0.iter().filter(|p| {
            let inside = |v: f32| (1.6 * voxel..1.2 - 1.6 * voxel).contains(&v);
            !(1e-3..0.2 - 1e-3).contains(&p[1]) && inside(p[0]) && inside(p[2])
        });
        let off = edge.map(|p| ((p[0] + p[2]) / voxel - n as f32 - 0.5) / 2_f32.sqrt());
        let far: Vec<_> = off.filter(|v| *v > -1.).map(f32::abs).collect();
        assert!(far.len() > 20);
        // They stray by up to 0.37.
        assert!(far.iter().all(|&v| v < 0.41), "{far:?}");
    }

    #[test]
    fn a_solid_wall_shows_its_outside_alone() {
        // It runs on in the part beside.
        let mut plan = Plan::new(Frame::level([0.; 3]));
        let seam = (BAY * 1000.) as i16;
        let bricks = (-2..2).flat_map(|x| (0..16).map(move |i| [x, i / 4, i % 4]));
        plan.seats.extend(bricks.map(|[x, y, z]| {
            let at = [seam + x * 225, y * 112, z * 75];
            Seat::new(at, [225, 112, 75], Material::Brick)
        }));
        assert_eq!(parts(&plan).len(), 2);
        let (mut pieces, beside) = (plan.built().pieces, plan.neighbours());
        let sides = |pieces: &[Piece]| {
            let mut sum = Skin::default();
            for place in parts(&plan).into_keys() {
                sum.add_part(&plan, &beside, pieces, place, Range::Near);
            }
            sum.indices.len() / 6
        };
        assert_eq!(sides(&pieces), 6 * 4 * 4);
        // A brick from its front leaves a hole with five sides.
        pieces.retain(|p| p.seat(&plan).at != [seam, 0, 150]);
        assert_eq!(sides(&pieces), 6 * 4 * 4 - 1 + 5);
    }

    #[test]
    fn sides_that_nobody_sees_are_left_out() {
        let plan = Building::Shop.plan(3, Frame::level([0.; 3]));
        let (pieces, beside) = (plan.built().pieces, plan.neighbours());
        let draw = |pieces: &[Piece]| {
            let mut sum = Skin::default();
            for place in parts(&plan).into_keys() {
                sum.add_part(&plan, &beside, pieces, place, Range::Near);
            }
            sum
        };
        let all = draw(&pieces);
        // A jar on a shelf shows hundreds of sides, and rightly so, and an old stone
        // has worn edges. Of the six that the others have, more than half are hidden.
        let six = |p: &&Piece| {
            let seat = p.seat(&plan);
            seat.material != Material::Limestone && !matches!(seat.form, Form::Round { .. })
        };
        let flat: Vec<_> = pieces.iter().filter(six).copied().collect();
        let sides = draw(&flat).indices.len() / 6;
        println!("{} pieces, {sides} sides", flat.len());
        assert!(sides < 3 * flat.len());
        // Those behind one that is gone show. It is one deep in a wall, which hid
        // more than it showed.
        let around = |i: &usize| beside[usize::from(pieces[*i].seat)].len();
        let mut rest = pieces.clone();
        rest.remove((0..pieces.len()).max_by_key(around).unwrap());
        assert!(draw(&rest).indices.len() > all.indices.len());
        // Whoever looks from outside sees no hole: a look ends where it would if
        // every side were there. Only through a joint 2 mm wide it may not, and
        // so the next look is 5 mm beside it.
        let whole = Skin::cluster(&plan, &pieces);
        for axis in 0..3 {
            let [first, beside] = [0.137, 0.237].map(|shift| {
                let [should, is] = [&whole, &all].map(|skin| looks(skin, axis, shift));
                assert!(should.len() > 9000, "{}", should.len());
                let same = |a: &[f32; 2], b: &[f32; 2]| (0..2).all(|k| (a[k] - b[k]).abs() < 1e-3);
                let mut holes = should;
                holes.retain(|at, ends| !is.get(at).is_some_and(|is| same(is, ends)));
                holes
            });
            let hole = first.iter().find(|(at, _)| beside.contains_key(*at));
            assert!(hole.is_none(), "{axis} {hole:?}");
        }
    }

    /// Where looks along an axis, 5 cm apart, first meet a surface from either
    /// end.
    fn looks(skin: &Skin, axis: usize, shift: f32) -> HashMap<[i32; 2], [f32; 2]> {
        const APART: f32 = 0.05;
        let p = skin.positions.as_chunks::<3>().0;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut ends = HashMap::new();
        for t in skin.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| {
                let p = p[i as usize];
                [p[u] / APART + shift, p[v] / APART + shift, p[axis]]
            });
            let twice =
                |a: V3, b: V3, c: V3| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let all = twice(a, b, c);
            let span = |k: usize| {
                let [lo, hi] = [a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k])];
                lo.ceil() as i32..=hi.floor() as i32
            };
            for (i, j) in span(0).flat_map(|i| span(1).map(move |j| (i, j))) {
                let at = [i as f32, j as f32, 0.];
                let share = [twice(at, b, c), twice(at, c, a), twice(at, a, b)].map(|v| v / all);
                if share.iter().all(|&v| v >= 0.) {
                    let far = share[0] * a[2] + share[1] * b[2] + share[2] * c[2];
                    let [lo, hi] = ends.entry([i, j]).or_insert([far; 2]);
                    (*lo, *hi) = (lo.min(far), hi.max(far));
                }
            }
        }
        ends
    }

    fn house() -> Plan {
        let turn = [0., 0., 1., 0.];
        let at = [4., 3., 0.2];
        cottage(7, Frame { at, turn })
    }

    /// All parts together are the whole without the faces that nobody sees.
    #[test]
    fn a_board_on_a_wall_looks_into_the_room_with_one_side() {
        // The shop has no walls between its rooms, but sheets that meet in corners.
        boards_look_into_the_room(Building::House(House::PLAIN), 18);
        boards_look_into_the_room(Building::Shop, 0);
    }

    /// `inner` of them are between two rooms, and may look into either.
    fn boards_look_into_the_room(building: Building, inner: i32) {
        let plan = building.plan(3, Frame::level([0.; 3]));
        let hall = plan.ends(&plan.halls[0]).next().expect("its own");
        let thin = |s: &Seat| {
            let [lo, hi] = plan.box_of(s);
            let wide = |k: &usize| hi[*k] - lo[*k];
            let axis = (0..3).min_by(|a, b| wide(a).total_cmp(&wide(b)))?;
            (axis < 2 && wide(&axis) < 0.05).then_some(axis)
        };
        // Those of the outer walls and of the one between the rooms, not of the ceiling.
        let boards = (0..plan.seats.len() as u16).filter_map(|i| {
            let seat = &plan.seats[usize::from(i)];
            let axis = thin(seat).filter(|_| seat.material == Material::Plasterboard)?;
            Some((i, axis))
        });
        let mut within = 0;
        let mut seen = 0;
        for (board, axis) in boards {
            let [lo, hi] = plan.box_of(&plan.seats[usize::from(board)]);
            let [from, to] = hall.map(|p| p[axis]);
            let between = lo[axis] - from > 0.5 && to - hi[axis] > 0.5;
            within += i32::from(between);
            let skin = Skin::cluster(&plan, &[plan.whole(board)]);
            let normals = skin.normals.as_chunks::<3>().0.iter();
            let faces = normals.zip(skin.colors.as_chunks::<4>().0);
            // y of the room is z of the picture.
            let sides = [-1., 1.].map(|way| {
                let side = faces.clone().filter(|(n, _)| n[2 * axis] * way > 0.9);
                side.map(|(_, c)| c[2] < 0.).collect::<Vec<_>>()
            });
            let inside = sides.map(|s| (s.iter().all(|&v| v), s.iter().any(|&v| v)));
            assert!(
                matches!(
                    inside,
                    [(true, true), (false, false)] | [(false, false), (true, true)]
                ),
                "{building:?} {board}: {inside:?}"
            );
            let inward = usize::from(lo[axis] + hi[axis] < from + to);
            assert!(
                between || inside[inward].0,
                "{building:?} {board} is turned around"
            );
            seen += 1;
        }
        assert!(seen > 12, "{seen} boards");
        assert_eq!(within, inner, "{building:?}");
    }

    /// Or a stone of a tower would lie in the yard as dark as its room was.
    #[test]
    fn what_left_its_hall_looks_the_same_under_the_sky() {
        let plan = Building::House(House::PLAIN).plan(5, Frame::level([0.; 3]));
        let faces = |skin: &Skin| -> Vec<f32> {
            let colors = skin.colors.as_chunks::<4>().0;
            colors.iter().map(|c| c[2]).collect()
        };
        let mut skin = Skin::cluster(&plan, &plan.built().pieces);
        let before = faces(&skin);
        skin.leave_hall();
        let after = faces(&skin);
        assert!(before.contains(&-1.) && before.iter().any(|&up| up >= 0.));
        for (before, after) in before.into_iter().zip(after) {
            assert_eq!(after, if before < 0. { OPEN } else { before });
        }
        let hall = &plan.halls[0];
        let middle: V3 = std::array::from_fn(|k| 5e-4 * f32::from(hall.from[k] + hall.to[k]));
        assert!(plan.shelters(middle));
        assert!(!plan.shelters([middle[0], middle[1], -5.]));
    }

    #[test]
    fn parts_make_the_whole() {
        for plan in [plan(), house()] {
            let mut pieces: Vec<Piece> = plan.built().pieces;
            let beside = plan.neighbours();
            // Whoever is next to a hole looks into it. What stands on the mortar
            // has hidden sides near it.
            pieces.retain(|p| p.seat % 23 != 5 && rough(p.seat(&plan)));
            let all = Skin::cluster(&plan, &pieces);
            let mut sum = Skin::default();
            for place in parts(&plan).into_keys() {
                sum.add_part(&plan, &beside, &pieces, place, Range::Near);
            }
            let faces = |skin: &Skin| {
                let corners = skin.positions.as_chunks::<3>().0;
                let mut faces = HashMap::new();
                for face in skin.indices.as_chunks::<3>().0 {
                    let at = face.map(|i| corners[i as usize].map(f32::to_bits));
                    *faces.entry(at).or_insert(0) += 1;
                }
                faces
            };
            let mut left_out = faces(&all);
            for (face, drawn) in faces(&sum) {
                *left_out.get_mut(&face).expect("a face of the whole") -= drawn;
            }
            let (whole, drawn) = (all.indices.len(), sum.indices.len());
            assert!(drawn < whole * 9 / 10, "{drawn} of {whole}");

            // The mortar goes around everything, so what is far from all of its
            // corners is deep inside.
            let kinds = all.uv1.as_chunks::<2>().0;
            let corners = all.positions.as_chunks::<3>().0;
            let mortar: Vec<_> = corners
                .iter()
                .zip(kinds)
                .filter(|(_, k)| k[1] == MORTAR)
                .collect();
            let hidden = left_out.iter().filter(|(_, &n)| n != 0);
            for (face, _) in hidden.step_by(11) {
                for corner in face.map(|c| c.map(f32::from_bits)) {
                    let near = mortar
                        .iter()
                        .map(|(m, _)| (0..3).map(|k| (m[k] - corner[k]).powi(2)).sum::<f32>());
                    let near = near.fold(f32::MAX, f32::min).sqrt();
                    assert!(near > 0.5 * CELL, "{near} at {corner:?}");
                }
            }
            assert!(all.normals.len() == all.positions.len());
            let mut numbers = all.normals.iter().chain(&all.positions);
            assert!(numbers.all(|v| v.is_finite()));
        }
    }

    #[test]
    fn from_afar_it_has_the_same_outline_and_few_faces() {
        for plan in [plan(), house()] {
            let mut pieces: Vec<Piece> = plan.built().pieces;
            let beside = plan.neighbours();
            pieces.retain(|p| p.seat % 23 != 5 && rough(p.seat(&plan)));
            // A broken one keeps its shape.
            pieces[7].cells.take(0);
            let [near, far] = [Range::Near, Range::Far].map(|range| {
                let mut sum = Skin::default();
                for place in parts(&plan).into_keys() {
                    sum.add_part(&plan, &beside, &pieces, place, range);
                }
                sum
            });
            let (few, many) = (far.indices.len(), near.indices.len());
            assert!(few * 5 < many, "{few} of {many}");
            assert_eq!(far.normals.len(), far.positions.len());
            let ends = |skin: &Skin, k: usize| {
                let along = skin.positions.iter().skip(k).step_by(3);
                along.fold([f32::MAX, f32::MIN], |[lo, hi], &v| [lo.min(v), hi.max(v)])
            };
            for k in 0..3 {
                let (a, b) = (ends(&near, k), ends(&far, k));
                assert!((0..2).all(|i| (a[i] - b[i]).abs() < 0.03), "{a:?} {b:?}");
            }
            // Its faces look the same ways.
            let area = |skin: &Skin, k: usize| -> f32 {
                let p = skin.positions.as_chunks::<3>().0;
                let faces = skin.indices.as_chunks::<3>().0.iter().map(|t| {
                    let [a, b, c] = t.map(|i| p[i as usize]);
                    let (i, j) = ((k + 1) % 3, (k + 2) % 3);
                    ((b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i])).max(0.)
                });
                faces.sum()
            };
            for k in 0..3 {
                let share = area(&far, k) / area(&near, k);
                assert!((0.8..1.).contains(&share), "{share} along {k}");
            }
        }
    }

    #[test]
    fn each_part_is_in_one_quarter() {
        let plan = Building::Castle.plan(3, Frame::level([-4., -4., 0.]));
        let quarters = quarters(&plan);
        assert!(quarters.len() > 1);
        let places = quarters.into_iter().flatten().flat_map(|g| g.places);
        let mut all = Vec::from_iter(places);
        all.sort_unstable();
        assert_eq!(all, Vec::from_iter(parts(&plan).into_keys()));
    }

    #[test]
    fn walls_around_a_room_take_few_draws_and_none_reaches_across_it() {
        use game_sim::mobpit::{boundary, pit_room, PitRoomContext};
        let ctx = PitRoomContext {
            seed: 7,
            x: 1,
            y: 1,
        };
        let fenced = boundary::fenced(&ctx, pit_room(&ctx).open);
        let mut plan = None;
        boundary::own(&ctx, fenced, &mut plan, |_| {});
        let plan = plan.unwrap();
        let groups = Vec::from_iter(quarters(&plan).into_iter().flatten());
        assert!(parts(&plan).len() > 60 && groups.len() < 16);
        for Group { area: [lo, hi], .. } in groups {
            assert!(hi[0] - lo[0] + hi[1] - lo[1] <= WIDE);
        }
    }

    #[test]
    fn a_part_that_changes_all_the_time_does_not_hold_up_the_others() {
        let mut due = [true; 4];
        let mut last = 0;
        for _ in 0..4 {
            let next = turn(&mut last, 4, |i| due[i]).unwrap();
            due[next] = next == 2;
        }
        assert_eq!(due, [false, false, true, false]);
        assert_eq!(turn(&mut last, 4, |i| due[i]), Some(2));
        assert_eq!(turn(&mut last, 4, |_| false), None);
    }

    #[test]
    fn one_has_to_come_closer_for_the_finer_shape_than_to_go_away() {
        let area = [[-1., -1.], [1., 1.]];
        let from = |x: f32, last: Range| last.next(area, [1. + x, 0., 0.]);
        assert_eq!(from(11., Range::Near), Range::Near);
        assert_eq!(from(11., Range::Far), Range::Far);
        assert_eq!(from(9., Range::Distant), Range::Near);
        assert_eq!(from(21., Range::Far), Range::Far);
        assert_eq!(from(21., Range::Distant), Range::Distant);
        assert_eq!(from(23., Range::Near), Range::Distant);
        // Up in the air as well.
        assert_eq!(Range::Near.next(area, [0., 13., 0.]), Range::Far);
    }

    /// What stands in a room with a village.
    fn village(x: i32, y: i32) -> Plan {
        use game_sim::mobpit::{self, living::Sites, roads, ruin, village, PitRoomContext};
        let seed = mobpit::DEFAULT_SEED;
        let ctx = PitRoomContext { seed, x, y };
        let (layout, ground) = (mobpit::pit_room(&ctx), mobpit::terrain(&ctx));
        let recipes = roads::settlement_recipes(&ctx, &layout, &ground);
        let sites = Sites::new(&ctx, &layout, &ground);
        let village = village::sites(&layout, &recipes, &ground);
        let level = |x, y| Some(ground.surface(x, y)?.0);
        ruin::plan(&ctx, &sites, &village, level).expect("a village")
    }

    #[test]
    fn the_outline_of_a_piece_is_closed_and_as_large_as_the_piece() {
        for (x, y) in [(-1, -10), (4, -11), (-4, -5)] {
            let plan = village(x, y);
            let (mut cut, mut kept) = (0, 0);
            for piece in plan.built().pieces {
                let seat = piece.seat(&plan);
                if seat.form != Form::Block {
                    continue;
                }
                let mut skin = Skin::default();
                let done = if rough(seat) {
                    skin.slab(&plan, &piece, None)
                } else {
                    skin.outline(&plan, &piece, true, &[], |_, _| false)
                };
                let whole = seat.cells.count() == seat.volume();
                assert!(done || !whole, "{seat:?}");
                cut += usize::from(!whole);
                kept += usize::from(!whole && done);
                let covers = matches!(
                    seat.material,
                    Material::Slate | Material::Tile | Material::Shingle
                );
                // Of some only the sides that one sees are drawn.
                if !done || covers || seat.size.iter().any(|&mm| mm < 60) {
                    continue;
                }
                assert!(closed(&skin), "{seat:?}");
                let cell: f32 = seat.cell().iter().product();
                let share = volume(&skin) / (cell * seat.cells.count() as f32);
                // A rough one stands back 2 mm, which is 12 % of a single cell.
                assert!((0.87..1.35).contains(&share), "{share} of {seat:?}");
            }
            assert!(kept * 20 >= cut * 19, "{kept} of {cut} in {x} {y}");
        }
    }

    #[test]
    fn a_village_has_fewer_faces_from_afar_and_the_same_outline() {
        let plan = village(-1, -10);
        let (pieces, beside) = (plan.built().pieces, plan.neighbours());
        let [near, far, distant] = [Range::Near, Range::Far, Range::Distant].map(|range| {
            let mut sum = Skin::default();
            for place in parts(&plan).into_keys() {
                sum.add_part(&plan, &beside, &pieces, place, range);
            }
            sum
        });
        assert!(far.indices.len() * 2 < near.indices.len());
        assert!(distant.indices.len() * 11 < near.indices.len());
        for coarse in [far, distant] {
            assert_eq!(coarse.normals.len(), coarse.positions.len());
            assert!(coarse.normals.iter().all(|v| v.is_finite()));
            for k in 0..3 {
                let [a, b] = [&near, &coarse].map(|skin| {
                    let along = skin.positions.iter().skip(k).step_by(3);
                    along.fold([f32::MAX, f32::MIN], |[lo, hi], &v| [lo.min(v), hi.max(v)])
                });
                assert!((0..2).all(|i| (a[i] - b[i]).abs() < 0.05), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn a_timber_is_straight_and_where_it_was_built() {
        let plan = house();
        for (i, seat) in plan.seats.iter().enumerate() {
            let piece = plan.whole(i as u16);
            let skin = Skin::cluster(&plan, &[piece]);
            let ([lo, hi], frame) = (piece.bounds(&plan), plan.frame(&piece));
            let most = if seat.material == Material::Oak {
                0.012
            } else {
                0.05
            };
            for &[x, up, y] in skin.positions.as_chunks::<3>().0 {
                let p = frame.find([x, y, up]);
                for k in 0..3 {
                    assert!((lo[k] - most..hi[k] + most).contains(&p[k]), "{seat:?}");
                }
            }
            assert!(skin.colors.as_chunks::<4>().0.iter().all(|c| c[3] == 0.));
        }
    }

    #[test]
    fn a_stone_is_drawn_where_it_lies() {
        let plan = plan();
        let piece = plan.whole(7);
        let skin = Skin::cluster(&plan, &[piece]);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        // A quarter turn about each axis.
        for k in 0..3 {
            let mut turn = [0., 0., 0., half];
            turn[k] = half;
            let lies = Loose {
                at: [3., 4., 5.],
                turn,
                pieces: vec![piece],
            };
            let (at, turn) = pose(center(&plan, &[piece]), &lies);
            let [lo, hi] = lies.boxes(&plan)[0];
            for &p in skin.positions.as_chunks::<3>().0 {
                let p = turned(turn, p);
                let [x, up, y]: V3 = std::array::from_fn(|k| at[k] + p[k]);
                for (k, v) in [x, y, up].into_iter().enumerate() {
                    assert!(
                        (lo[k] - 0.04..hi[k] + 0.04).contains(&v),
                        "{k} {v} {lo:?} {hi:?}"
                    );
                }
            }
        }
    }
}
