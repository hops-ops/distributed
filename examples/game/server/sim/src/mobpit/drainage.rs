//! Physical elevations in the seeded lattice. The simulation, targeting,
//! terrain mesh, vegetation and water all read the same half-metre samples.
use super::*;
use distributed_game_world::water::{self, Basin, Inlet, WaterSample};
use std::rc::Rc;

/// Low water datum and the maximum fluvial incision. The continental
/// shelf continues below the streams and pools feeding it.
pub const BASIN: Basin = Basin {
    bank: 0.48,
    depth: 0.72,
};

/// Bottom of the outer reef. Leave headroom in the quantised elevation
/// channel and keep a distinct floor below that for unsupported falls.
pub const REEF_FLOOR: f32 = -3.6;

/// A grade below 1/sqrt(2) also bounds travel across the steepest
/// diagonal of a triangle. Leave room for the quantized player position.
pub(super) const GRADE: f32 = 0.67;

/// Leave at least 18 cm of water beneath the centre of a wet crossing.
/// The same ceiling constrains hills and the pads supporting buildings.
pub(super) fn inlet_ceiling(setback: f32) -> f32 {
    (setback * GRADE - BASIN.bank - 0.18).max(0.)
}

fn survey_axis(p: f32) -> f32 {
    (p + arena::HALF) * (grid::CELL / ROOM_SIZE)
}

/// Survey at a point inside a room. The noise lattice uses local coordinates
/// so a half-metre step survives even at the farthest room.
pub fn survey(seed: u32, room: (i32, i32), x: f32, y: f32) -> WaterSample {
    let local = (survey_axis(x), survey_axis(y));
    let field = water::survey(|salt, spacing| grid::noise(seed, salt, room, local, spacing));
    drained(field, upland::upland(seed, room).mountain(x, y)).water
}

/// Sample the same room coordinates as [`survey`] at `(axis[column], axis[row])`.
/// An ordered in-room axis lets shore textures and water meshes share the
/// terrain generator's lattice rows across an entire square.
pub fn survey_square(
    seed: u32,
    room: (i32, i32),
    axis: &[f32],
) -> impl Fn(usize, usize) -> WaterSample + '_ {
    let regular = !axis.is_empty()
        && axis.is_sorted()
        && axis[0] >= -arena::HALF
        && axis[axis.len() - 1] <= arena::HALF
        && room.0 < i32::MAX
        && room.1 < i32::MAX;
    let grid = regular.then(|| SurveyGrid::new(seed, room, axis));
    move |column, row| match &grid {
        Some(grid) => grid.sample(column, row).water,
        None => survey(seed, room, axis[column], axis[row]),
    }
}

/// How high the ground of a room stands at a place, before water wears it down.
pub fn dry_ground(seed: u32, room: (i32, i32)) -> impl Fn(f32, f32) -> f32 {
    // Not the shared one: whoever looks at many rooms would push out those close by.
    let (relief, land) = (Relief::new(seed, room), upland::upland(seed, room));
    move |x, y| relief.height(x, y) + land.at(x, y)
}

/// High ground sheds its water.
fn drained(mut field: water::Survey, height: f32) -> water::Survey {
    if height > 0. {
        field.foreshore_depth -= 0.5 * height;
        field.water.depth -= 0.5 * height;
        let wet = (1. - height).max(0.);
        field.water.sea *= wet;
        field.water.flow *= wet;
    }
    field
}

/// The signed contour underlying the surveyed channel incision.
pub(super) fn channel_signal(seed: u32, room: (i32, i32), p: [f32; 2]) -> f32 {
    let local = (survey_axis(p[0]), survey_axis(p[1]));
    water::channel_signal(|salt, spacing| grid::noise(seed, salt, room, local, spacing))
}

/// Marine exposure for the native atlas and terrain materials. Use the
/// owner's local coordinates, including for the dry side of a room cut.
pub fn coast(seed: u32, room: (i32, i32)) -> water::coast::Coast {
    water::coast::Coast::survey(ROOM_SIZE, |[x, y]| {
        let delta = (owner(x), owner(y));
        survey(
            seed,
            offset(room, delta),
            x - delta.0 as f32 * ROOM_SIZE,
            y - delta.1 as f32 * ROOM_SIZE,
        )
        .sea
    })
}

/// Strong marine exposure extends well below the ordinary river bed.
/// Keep this independent of generated foundations, which deliberately make
/// their own survey positions dry.
const OFFSHORE_EXPOSURE: f32 = 0.8;

fn protected(seed: u32, room: Cell) -> bool {
    room.0.unsigned_abs().saturating_add(room.1.unsigned_abs()) < 2
        || boss_room(seed, hood_of(room)) == room
}

// One bounded, seed-aware cache serves the repeated layout and halo
// generation passes. Neither travel nor live weather can change this result.
type OffshoreEntry = Option<((u32, i32, i32), bool)>;
thread_local! {
    static OFFSHORE: RefCell<[OffshoreEntry; 256]> = const { RefCell::new([None; 256]) };
}

/// A wholly marine room can retain its creatures and natural reef without
/// deliberately raised terrain or land-based construction. The entrance,
/// boss arena and any room with a surveyed trench retain their original layout.
pub fn offshore_room(seed: u32, room: Cell) -> bool {
    let key = (seed, room.0, room.1);
    let index = (room.0.rem_euclid(16) + 16 * room.1.rem_euclid(16)) as usize;
    OFFSHORE.with_borrow_mut(|cache| {
        let slot = &mut cache[index];
        if let Some((found, offshore)) = *slot {
            if found == key {
                return offshore;
            }
        }
        let marine = |x, y| survey(seed, room, x, y).sea >= OFFSHORE_EXPOSURE;
        let offshore = marine(0., 0.)
            && !protected(seed, room)
            && [-16., 0., 16.].into_iter().all(|x| {
                [-16., 0., 16.]
                    .into_iter()
                    .all(|y| (x == 0. && y == 0.) || marine(x, y))
            })
            && room_holes(seed, room).is_empty();
        *slot = Some((key, offshore));
        offshore
    })
}

/// Entire shared marine passages can stay open. Test paired approaches
/// along the full width, including both sides of the shared physical cut.
/// A mixed shoreline keeps the ordinary seeded wall treatment.
pub(super) fn offshore_edge(seed: u32, room: Cell, step: Cell) -> bool {
    let next = offset(room, step);
    if protected(seed, room) || protected(seed, next) {
        return false;
    }
    let exposed = |cell: Cell, dir: Cell, lateral: f32| {
        let axial = arena::HALF - 3.;
        let x = dir.0 as f32 * axial + dir.1.abs() as f32 * lateral;
        let y = dir.1 as f32 * axial + dir.0.abs() as f32 * lateral;
        survey(seed, cell, x, y).sea >= OFFSHORE_EXPOSURE
    };
    let back = (-step.0, -step.1);
    [0., -8., 8., -17., 17.]
        .into_iter()
        .all(|lateral| exposed(room, step, lateral) && exposed(next, back, lateral))
}

fn deeply_submerged(seed: u32, room: Cell, obstacle: &Obstacle) -> bool {
    let marine = |x: f32, y: f32| {
        let delta = (owner(x), owner(y));
        survey(
            seed,
            offset(room, delta),
            x - delta.0 as f32 * ROOM_SIZE,
            y - delta.1 as f32 * ROOM_SIZE,
        )
        .sea >= OFFSHORE_EXPOSURE
    };
    let r = obstacle.r + 1.75;
    marine(obstacle.x, obstacle.y)
        && RING8
            .iter()
            .all(|(dx, dy)| marine(obstacle.x + dx * r, obstacle.y + dy * r))
}

/// Open sandy strips of a continental edge before reserving terrain under
/// its buildings. Preserve the original dry headlands and landmarks, but
/// do not raise artificial islands from an entirely submerged footprint.
/// The classic pillar pattern retains its original mixed-land layout.
pub(super) fn open_beach(seed: u32, room: Cell, props: &mut Vec<Obstacle>, classic: bool) {
    let sea = |x, y| survey(seed, room, x, y).sea;
    let mut inland = false;
    let mut exposed = false;
    for y in [-16., 0., 16.] {
        for x in [-16., 0., 16.] {
            let water = sea(x, y);
            inland |= water <= 0.01;
            exposed |= water >= 0.45;
        }
    }
    if !exposed {
        return;
    }
    let remove_deep = !protected(seed, room) && room_holes(seed, room).is_empty();
    props.retain(|o| {
        if remove_deep && deeply_submerged(seed, room, o) {
            return false;
        }
        if classic || !inland || o.look >= 3 || (o.look == 1 && o.r >= 1.6) {
            return true;
        }
        let r = o.r + 1.75;
        [[0., 0.], [r, 0.], [-r, 0.], [0., r], [0., -r]]
            .into_iter()
            .all(|[dx, dy]| sea(o.x + dx, o.y + dy) < 0.08)
    });
}

fn owner(p: f32) -> i32 {
    if p >= arena::HALF {
        1
    } else if p < -arena::HALF {
        -1
    } else {
        0
    }
}

// Each channel is sampled thousands of times over a small patch. Reuse
// its lattice corners and both separable interpolation coordinates. The
// signed-cell and f32 arithmetic here matches grid::noise exactly.
const CHANNELS: [(u32, i32); 8] = [
    (234, 256),
    (235, 64),
    (236, 16),
    (204, 64),
    (205, 32),
    (206, 8),
    (207, 16),
    (208, 8),
];

#[derive(Clone, Copy)]
struct AxisPoint {
    corner: usize,
    weight: f32,
}

struct NoiseAxis {
    base: i32,
    points: Vec<AxisPoint>,
    corners: usize,
}

impl NoiseAxis {
    fn new(samples: &[(i32, f32)], spacing: i32) -> Self {
        let lattice = |c: i32, l: f32| {
            let s = spacing as f32;
            let (index, fraction) = if spacing <= grid::CELL as i32 {
                let per = grid::CELL as i32 / spacing;
                let k = ((l / s).floor() as i32).clamp(0, per);
                let frac = (l - (k * spacing) as f32) / s;
                (c.wrapping_mul(per).wrapping_add(k), frac)
            } else {
                let n = spacing / grid::CELL as i32;
                let mut i = c.div_euclid(n);
                let mut off = (c - i * n) as f32 * grid::CELL + l;
                if off >= s {
                    i = i.wrapping_add(1);
                    off -= s;
                }
                (i, off / s)
            };
            (index, fraction * fraction * (3. - 2. * fraction))
        };
        let base = lattice(samples[0].0, samples[0].1).0;
        let points: Vec<_> = samples
            .iter()
            .map(|&(c, l)| {
                let (index, weight) = lattice(c, l);
                AxisPoint {
                    corner: index.wrapping_sub(base) as usize,
                    weight,
                }
            })
            .collect();
        let corners = points.iter().map(|p| p.corner).max().unwrap_or(0) + 2;
        Self {
            base,
            points,
            corners,
        }
    }
}

struct NoiseWindow {
    width: usize,
    y: Vec<AxisPoint>,
    rows: Vec<f32>,
}
impl NoiseWindow {
    fn new(seed: u32, salt: u32, spacing: i32, axes: [&[(i32, f32)]; 2]) -> Self {
        let x = NoiseAxis::new(axes[0], spacing);
        let y = NoiseAxis::new(axes[1], spacing);
        // Interpolate horizontally once per lattice row. Every terrain
        // sample then takes the same final vertical lerp as grid::noise.
        let width = x.points.len();
        let mut rows = Vec::with_capacity(width * y.corners);
        let mut corners = Vec::with_capacity(x.corners);
        for j in 0..y.corners {
            corners.clear();
            for i in 0..x.corners {
                corners.push(grid::unit(grid::mix(
                    seed,
                    salt,
                    x.base.wrapping_add(i as i32),
                    y.base.wrapping_add(j as i32),
                )));
            }
            rows.extend(x.points.iter().map(|p| {
                let a = corners[p.corner];
                let b = corners[p.corner + 1];
                a + (b - a) * p.weight
            }));
        }
        Self {
            width,
            y: y.points,
            rows,
        }
    }
    fn sample(&self, i: usize, j: usize) -> f32 {
        let y = self.y[j];
        let k = y.corner * self.width + i;
        let a = self.rows[k];
        let b = self.rows[k + self.width];
        a + (b - a) * y.weight
    }
}

struct SurveyGrid {
    channels: [NoiseWindow; 8],
    upland: std::rc::Rc<upland::Upland>,
    positions: Vec<f32>,
}
impl SurveyGrid {
    fn new(seed: u32, room: Cell, positions: &[f32]) -> Self {
        let axis = |room: i32| {
            positions
                .iter()
                .map(|&p| {
                    let step = owner(p);
                    (room + step, survey_axis(p - step as f32 * ROOM_SIZE))
                })
                .collect::<Vec<_>>()
        };
        let x = axis(room.0);
        let y = axis(room.1);
        let channels =
            CHANNELS.map(|(salt, spacing)| NoiseWindow::new(seed, salt, spacing, [&x, &y]));
        Self {
            channels,
            upland: upland::upland(seed, room),
            positions: positions.to_vec(),
        }
    }
    fn sample(&self, i: usize, j: usize) -> water::Survey {
        let field = water::survey(|salt, _| {
            let channel = match salt {
                234 => 0,
                235 => 1,
                236 => 2,
                204 => 3,
                205 => 4,
                206 => 5,
                207 => 6,
                208 => 7,
                _ => unreachable!("water survey channel"),
            };
            self.channels[channel].sample(i, j)
        });
        drained(
            field,
            self.upland.mountain(self.positions[i], self.positions[j]),
        )
    }
}

type Cell = (i32, i32);
fn offset(cell: Cell, step: Cell) -> Cell {
    (cell.0 + step.0, cell.1 + step.1)
}

// Only join wet approaches. Both neighbours evaluate the exact same two
// half-channels. A remote puddle in a dry room cannot open a flooded door.
pub(super) fn inlet(seed: u32, cell: Cell, step: Cell) -> Option<Inlet> {
    if super::city::block(seed, cell).is_some()
        || super::city::block(seed, offset(cell, step)).is_some()
    {
        return None;
    }
    let wet = |at: Cell, dir: Cell| {
        let mut count = 0;
        for d in [3., 5., 7.] {
            let axial = arena::HALF - d;
            for lateral in [-1.5, 0., 1.5] {
                let x = dir.0 as f32 * axial + dir.1.abs() as f32 * lateral;
                let y = dir.1 as f32 * axial + dir.0.abs() as f32 * lateral;
                // A positive signal can cut a shallow pool. Requiring extra
                // depth here can leave a dry sill between two visible pools.
                // The three independent wet samples already reject a puddle.
                if survey(seed, at, x, y).depth > 0. {
                    count += 1;
                    if count == 3 {
                        return true;
                    }
                }
            }
        }
        false
    };
    if !wet(cell, step) || !wet(offset(cell, step), (-step.0, -step.1)) {
        return None;
    }
    Some(Inlet {
        half_width: 2.2,
        reach: 6.75,
        strength: 0.128,
    })
}

struct Footing {
    center: [f32; 2],
    radius: f32,
    level: f32,
    apron: water::coast::TidalApron,
}

fn tidal_apron(seed: u32, cell: Cell) -> water::coast::TidalApron {
    water::coast::TidalApron::new(grid::mix(
        seed,
        7904,
        cell.0.div_euclid(3),
        cell.1.div_euclid(3),
    ))
}

/// A foundation's erosion and deposition pattern is also used when
/// painting its exposed geology. This profile never changes its footing.
pub fn foundation_apron(seed: u32, cell: Cell, center: [f32; 2]) -> water::coast::TidalApron {
    tidal_apron(seed, cell).around_foundation(grid::mix(
        seed ^ center[0].to_bits() ^ center[1].to_bits().rotate_left(13),
        7905,
        cell.0,
        cell.1,
    ))
}

struct Relief {
    city: bool,
    open: u8,
    apron: water::coast::TidalApron,
    hills: Vec<Hill>,
    holes: Vec<Hole>,
    flat: Vec<(f32, f32, f32)>,
    levels: Vec<Footing>,
}
impl Relief {
    /// Adjacent surveys share six of their nine rooms. These are seeded
    /// support heights, before any player excavations or building damage.
    /// Keep the five-by-five window and its one-room apron in bounded slots.
    fn shared(seed: u32, cell: Cell) -> Rc<Self> {
        type Entry = Option<((u32, Cell), Rc<Relief>)>;
        thread_local! {
            static CACHE: RefCell<[Entry; 64]> = const { RefCell::new([const { None }; 64]) };
        }
        let index = (cell.0.rem_euclid(8) + 8 * cell.1.rem_euclid(8)) as usize;
        let key = (seed, cell);
        if let Some((_, relief)) =
            CACHE.with_borrow(|entries| entries[index].clone().filter(|e| e.0 == key))
        {
            return relief;
        }
        let relief = Rc::new(Self::new(seed, cell));
        CACHE.with_borrow_mut(|entries| entries[index] = Some((key, Rc::clone(&relief))));
        relief
    }

    fn new(seed: u32, cell: Cell) -> Self {
        let apron = tidal_apron(seed, cell);
        let obstacles = room_obstacles(seed, cell).1;
        let hills = room_hills(seed, cell);
        let flat = ramp_and_platform_circles(seed, cell);
        let levels = obstacles
            .iter()
            .zip(footing_levels(seed, cell, &obstacles, &hills, &flat))
            .map(|(o, level)| Footing {
                center: [o.x, o.y],
                radius: o.r + 1.,
                level,
                apron: foundation_apron(seed, cell, [o.x, o.y]),
            })
            .collect();
        Self {
            city: super::city::block(seed, cell).is_some(),
            open: open_sides(seed, cell),
            apron,
            hills,
            holes: room_holes(seed, cell),
            flat,
            levels,
        }
    }

    fn height(&self, x: f32, y: f32) -> f32 {
        if self
            .holes
            .iter()
            .any(|h| x > h.x0 && x < h.x1 && y > h.y0 && y < h.y1)
        {
            return HOLE;
        }
        if self.hills.is_empty() {
            return 0.;
        }
        let z = hill_height(&self.hills, &self.flat, x, y);
        let mut pull = (1., 0.);
        for footing in &self.levels {
            let (dx, dy) = (x - footing.center[0], y - footing.center[1]);
            let w = ease(((dx * dx + dy * dy).sqrt() - footing.radius) / 2.);
            if w < pull.0 {
                pull = (w, footing.level);
            }
        }
        let (w, level) = pull;
        let z = level + (z * wall_fade(x, y) - level) * w;
        let wall = arena::HALF - x.abs().max(y.abs());
        z * ease(wall - 0.5)
    }

    // Keep the ground level under foundations and ramps. Force the rim of
    // a trench above the water table, including under a stepping stone.
    fn clearance(&self, x: f32, y: f32, mut d: f32, exposure: f32) -> f32 {
        if self.city {
            // Grade the far bank towards the paved edge on both room halos.
            return d.min(x.abs().max(y.abs()) - arena::HALF);
        }
        for h in &self.holes {
            d = d.min((x - h.x1).max(h.x0 - x).max(y - h.y1).max(h.y0 - y) - 0.55);
        }
        for footing in &self.levels {
            let delta = [x - footing.center[0], y - footing.center[1]];
            let distance = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
            d = d.min(
                footing
                    .apron
                    .clearance(delta, distance, footing.radius, exposure),
            );
        }
        for &(ox, oy, r) in &self.flat {
            let (dx, dy) = (x - ox, y - oy);
            let distance = (dx * dx + dy * dy).sqrt();
            d = d.min(self.apron.clearance([dx, dy], distance, r + 0.25, exposure));
        }
        d
    }
}

pub(super) struct Catchment {
    seed: u32,
    cell: Cell,
    relief: [Rc<Relief>; 9],
    inlets: [Option<Inlet>; 4],
}

impl Catchment {
    pub(super) fn new(seed: u32, cell: Cell) -> Self {
        Self {
            seed,
            cell,
            relief: std::array::from_fn(|i| {
                Relief::shared(seed, offset(cell, (i as i32 % 3 - 1, i as i32 / 3 - 1)))
            }),
            inlets: DOORWAYS.map(|(_, step)| inlet(seed, cell, step)),
        }
    }
    /// Carving into a descending hillside can combine two individually
    /// gentle grades into a ledge. Bound the final surface before handing
    /// it to prediction, raycasts or either renderer.
    pub(super) fn terrain(&self, edge: f32, cell: f32) -> Heightfield {
        let n = (2. * edge / cell) as usize + 1;
        let upland = upland::upland(self.seed, self.cell);
        let sample = |i: usize| i as f32 * cell - edge;
        if portal::temple(self.cell) {
            // Cut from stone: no soil lies on it and no water wears it.
            let heights = (0..n * n)
                .map(|i| upland.at(sample(i % n), sample(i / n)))
                .collect();
            return Heightfield::from_samples([-edge, -edge], cell, n, n, heights).triangulated();
        }
        let grade = water::BankGrade { rise: cell * GRADE };
        let halo = grade.halo(TERRAIN_TOP - REEF_FLOOR);
        let width = n + halo * 2;
        let at = |i: usize| (i as isize - halo as isize) as f32 * cell - edge;
        let positions: Vec<_> = (0..width).map(at).collect();
        let survey = SurveyGrid::new(self.seed, self.cell, &positions);
        let mut heights = Vec::with_capacity(width * width);
        // Include the foot of each mountain in the bank grade, including
        // the halo shared with neighbours. Adding it after smoothing can
        // combine two walkable slopes into an impassable shoreline.
        const APRON: f32 = 1.0;
        for (j, &y) in positions.iter().enumerate() {
            for (i, &x) in positions.iter().enumerate() {
                let bed = self.bed(x, y, survey.sample(i, j));
                let foot = upland.at(x, y).min(APRON);
                heights.push((bed + foot).min(TERRAIN_TOP));
            }
        }
        grade.smooth(&mut heights, width, |i| {
            let (x, y) = (at(i % width), at(i / width));
            let owner = |v: f32| ((v + arena::HALF) / ROOM_SIZE).floor() as i32;
            let (a, b) = (owner(x), owner(y));
            let (x, y) = (x - a as f32 * ROOM_SIZE, y - b as f32 * ROOM_SIZE);
            upland.at(at(i % width), at(i / width)) > 0.
                || self.relief[(4 + a + b * 3) as usize]
                    .levels
                    .iter()
                    .any(|footing| {
                        footing.level > 0.
                            && (x - footing.center[0]).powi(2) + (y - footing.center[1]).powi(2)
                                <= footing.radius * footing.radius
                    })
        });
        for j in 0..n {
            let start = (j + halo) * width + halo;
            heights.copy_within(start..start + n, j * n);
        }
        heights.truncate(n * n);
        if upland.level() {
            return Heightfield::from_samples([-edge, -edge], cell, n, n, heights).triangulated();
        }
        let obstacles = room_obstacles(self.seed, self.cell).1;
        for (i, height) in heights.iter_mut().enumerate() {
            let (x, y) = (sample(i % n), sample(i / n));
            let foot = upland.at(x, y).min(APRON);
            *height += upland.terraced(x, y, &obstacles) - foot;
        }
        Heightfield::from_samples([-edge, -edge], cell, n, n, heights).triangulated()
    }

    fn bed(&self, x: f32, y: f32, field: water::Survey) -> f32 {
        let mut signal = field.foreshore_depth;
        let half = arena::HALF;
        let dx = x.abs() - half;
        let dy = y.abs() - half;
        let owner = (owner(x), owner(y));
        let at = |a: i32, b: i32| &self.relief[(4 + a + 3 * b) as usize];
        let px = x - owner.0 as f32 * ROOM_SIZE;
        let py = y - owner.1 as f32 * ROOM_SIZE;
        let site = at(owner.0, owner.1);
        let ground = site.height(px, py);
        if ground == HOLE {
            return HOLE;
        }
        let mut datum = ground;
        // The inlet's reach is independent of room ownership. Its banks
        // run through the opening. Solid jambs and posts keep a dry footing.
        let side_x = usize::from(x < 0.);
        let side_y = 2 + usize::from(y < 0.);
        let mut clearance = (dx * dx + dy * dy).sqrt();
        for (i, d, across) in [(side_x, dx, y), (side_y, dy, x)] {
            if let Some(inlet) = self.inlets[i] {
                signal = signal.max(inlet.survey(d, across));
                datum = datum.min(inlet_ceiling(inlet.setback(d, across, 0.)));
            }
            let axis = if i < 2 {
                usize::from(px < 0.)
            } else {
                2 + usize::from(py < 0.)
            };
            if site.open & DOORWAYS[axis].0 == 0 {
                let a = (DOOR_HALF - across.abs()).max(0.);
                clearance = clearance.min((d * d + a * a).sqrt());
            }
        }
        if signal < -0.15 || clearance == 0. {
            return datum;
        }
        // Structures near an open edge affect both owners. The halo is
        // wider than the longest excavation taper. Canonical sample positions
        // make the entire handoff overlap bit-identical even across zero.
        let nearby = |p: f32| {
            if p.abs() > half - 10. {
                p.signum() as i32
            } else {
                0
            }
        };
        let (sx, sy) = (nearby(x), nearby(y));
        // Leave the channel through the doorway and its upstream approach
        // open. Only exposed ocean foundations build a leeward sand spit.
        let exposure =
            ease((field.water.sea - 0.18) / 0.72) * ease((px.abs().min(py.abs()) - 2.3) / 3.2);
        for b in sy.min(0)..=sy.max(0) {
            for a in sx.min(0)..=sx.max(0) {
                clearance = at(a, b).clearance(
                    x - a as f32 * ROOM_SIZE,
                    y - b as f32 * ROOM_SIZE,
                    clearance,
                    exposure,
                );
            }
        }
        // A river may have a strong depth signal but no access to the sea.
        // Only the sea channel opens the shelf. Use the same footing taper
        // for the entire cut, including the 2 m shared handoff apron.
        let offshore = ease((field.water.sea - 0.61) / 0.39);
        let shelf = (BASIN.minimum() - REEF_FLOOR) * offshore;
        let incision = (BASIN.incision(signal) + shelf).min(0.42 * clearance.max(0.));
        (datum - incision).max(REEF_FLOOR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_mesh_and_shore_squares_match_point_samples_including_edges() {
        let mesh: Vec<_> = (0..=80)
            .map(|i| i as f32 * TERRAIN_CELL - arena::HALF)
            .collect();
        let shore: Vec<_> = (0..40).map(|i| i as f32 + 0.5 - arena::HALF).collect();
        for (seed, room) in [
            (DEFAULT_SEED, (2, -7)),
            (DEFAULT_SEED, (6, 8)),
            (0, (-32, 32)),
            (42, (536870911, -536870912)),
        ] {
            for axis in [mesh.as_slice(), &shore, &[1., 0., -1.]] {
                let grid = survey_square(seed, room, axis);
                for (j, &y) in axis.iter().enumerate() {
                    for (i, &x) in axis.iter().enumerate() {
                        let expected = survey(seed, room, x, y);
                        let actual = grid(i, j);
                        assert_eq!(
                            [actual.depth, actual.sea, actual.flow].map(f32::to_bits),
                            [expected.depth, expected.sea, expected.flow].map(f32::to_bits),
                            "seed {seed} room {room:?} at ({x},{y})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn cached_survey_is_bit_identical_on_the_full_halo() {
        let grade = water::BankGrade {
            rise: TERRAIN_CELL * GRADE,
        };
        let halo = grade.halo(TERRAIN_TOP - REEF_FLOOR);
        let edge = arena::HALF + PASSAGE;
        let width = (2. * edge / TERRAIN_CELL) as usize + 1 + halo * 2;
        let positions: Vec<_> = (0..width)
            .map(|i| (i as isize - halo as isize) as f32 * TERRAIN_CELL - edge)
            .collect();
        for (seed, room) in [
            (DEFAULT_SEED, (-1, -2)),
            (DEFAULT_SEED, (0, 0)),
            (0, (-32, 32)),
            (17, (-999986, 998910)),
            (u32::MAX, (456789, -987654)),
            (42, (536870911, -536870912)),
        ] {
            let window = SurveyGrid::new(seed, room, &positions);
            for (j, &y) in positions.iter().enumerate() {
                for (i, &x) in positions.iter().enumerate() {
                    let (a, b) = (owner(x), owner(y));
                    let expected = survey(
                        seed,
                        offset(room, (a, b)),
                        x - a as f32 * ROOM_SIZE,
                        y - b as f32 * ROOM_SIZE,
                    );
                    let actual = window.sample(i, j).water;
                    assert_eq!(
                        [actual.depth, actual.sea, actual.flow].map(f32::to_bits),
                        [expected.depth, expected.sea, expected.flow].map(f32::to_bits),
                        "seed {seed} room {room:?} at ({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn adjoining_rooms_own_identical_passage_samples_including_the_bed() {
        let mut wet = 0;
        let mut dry = 0;
        for (seed, cell) in [
            (DEFAULT_SEED, (-1, -2)),
            (DEFAULT_SEED, (-3, -3)),
            (DEFAULT_SEED, (23, -6)),
            (DEFAULT_SEED, (-4, -4)),
            (0, (0, 0)),
            (17, (-999986, 998910)),
            (u32::MAX, (456789, -987654)),
        ] {
            let a = room_terrain(seed, cell);
            let sample = |field: &Heightfield, x: f32, y: f32| {
                let index = |p: f32| ((p + arena::HALF + PASSAGE) / TERRAIN_CELL) as usize;
                field.samples()[index(y) * field.size().0 + index(x)]
            };
            for (_, step) in DOORWAYS {
                let b = room_terrain(seed, offset(cell, step));
                for i in -4..=4 {
                    let along = arena::HALF + i as f32 * TERRAIN_CELL;
                    for j in -40..=40 {
                        let across = j as f32 * TERRAIN_CELL;
                        let xy = |d| {
                            if step.0 != 0 {
                                (d * step.0 as f32, across)
                            } else {
                                (across, d * step.1 as f32)
                            }
                        };
                        let (ax, ay) = xy(along);
                        let (bx, by) = xy(along - ROOM_SIZE);
                        let left = sample(&a, ax, ay);
                        let right = sample(&b, bx, by);
                        assert_eq!(
                            left, right,
                            "seed {seed} at {cell:?} via {step:?} ({ax}, {ay})"
                        );
                        if left != HOLE {
                            if left < BASIN.level() {
                                wet += 1;
                            } else {
                                dry += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(wet > 100 && dry > 100);
    }

    #[test]
    fn paired_inlets_have_a_submerged_walkable_approach() {
        for (seed, cell, step) in [
            // Shallow margins on the north approach used to be ignored.
            (DEFAULT_SEED, (3, 1), (0, 1)),
            (u32::MAX, (456792, -987653), (1, 0)),
            (DEFAULT_SEED, (-3, -5), (1, 0)),
            (DEFAULT_SEED, (-1, -2), (1, 0)),
            (2_288_495_565, (0, -1), (0, 1)),
            (9_918_772, (-503, 496), (0, 1)),
        ] {
            assert!(inlet(seed, cell, step).is_some());
            for (room, sign) in [(cell, 1.), (offset(cell, step), -1.)] {
                let collision = room_terrain(seed, room);
                let mesh = terrain(&PitRoomContext {
                    seed,
                    x: room.0,
                    y: room.1,
                });
                for i in 0..=20 {
                    let along = (arena::HALF - i as f32 * 0.25) * sign;
                    let (x, y) = (along * step.0 as f32, along * step.1 as f32);
                    let (h, n) = collision.height_at([x, y]).unwrap();
                    let (visual, _) = mesh.surface(x, y).unwrap();
                    assert_eq!(h, visual);
                    assert!(
                        h < BASIN.level() && collide::walkable(n),
                        "{seed} {room:?} {x} {y} {h}"
                    );
                }
            }
        }
    }

    #[test]
    fn wading_both_ways_keeps_the_player_grounded_in_the_water() {
        for (from, step) in [
            ((-1, -2), (1, 0)),
            ((0, -2), (-1, 0)),
            // A tall plateau on the old west approach used to block
            // movement at x = -18.2, before reaching the threshold.
            ((-2, -5), (-1, 0)),
            ((-3, -5), (1, 0)),
            ((-3, -3), (0, 1)),
            ((-3, -2), (0, -1)),
        ] {
            let (dx, dy) = (step.0 as f32, step.1 as f32);
            let origin = PitRoomContext {
                seed: DEFAULT_SEED,
                x: from.0,
                y: from.1,
            };
            let mut room = origin;
            let (x, y) = (dx * 18., dy * 18.);
            let (z, _) = room_terrain(origin.seed, from).height_at([x, y]).unwrap();
            let mut state = canonicalize(PitState {
                x,
                y,
                z,
                ..Default::default()
            });
            let input = PitInput {
                mx: step.0 as i8 * 127,
                my: step.1 as i8 * 127,
                ..Default::default()
            };
            let mut transfers = 0;
            for _ in 0..26 {
                state = pit_step(&state, &input, &room, arena::DT);
                assert!(state.z < BASIN.level(), "{origin:?} {state:?}");
                assert_eq!(state.air, 0, "{origin:?} {state:?}");
                if let Some(through) = crossing(state.x, state.y) {
                    assert_eq!(through, step);
                    let old = state;
                    state = into_neighbour(step, state);
                    assert_eq!((old.z, old.vx, old.vy), (state.z, state.vx, state.vy));
                    assert!(admissible(&state));
                    transfers += 1;
                    room.x += step.0;
                    room.y += step.1;
                }
            }
            assert_eq!(transfers, 1);
        }
        assert!(!admissible(&PitState {
            z: earth::BEDROCK - 0.1,
            ..Default::default()
        }));
    }
    #[test]
    fn entirely_marine_rooms_have_deep_clear_beds_and_coherent_open_edges() {
        let seed = DEFAULT_SEED;
        assert!(!offshore_room(seed, (0, 0)));
        assert!(
            !offshore_room(seed, (6, 8)),
            "the mixed shore retains its land layout"
        );
        assert!(offshore_room(seed, (6, 9)));
        assert!(offshore_room(seed, (-11, -12)));
        for cell in [(6, 9), (-11, -12)] {
            let layout = pit_room(&PitRoomContext {
                seed,
                x: cell.0,
                y: cell.1,
            });
            assert!(!layout.boss && !layout.mobs.is_empty());
            assert!(
                layout.obstacles.is_empty()
                    && layout.ramps.is_empty()
                    && layout.platforms.is_empty()
                    && layout.holes.is_empty()
            );
            assert!(room_hills(seed, cell).is_empty());
            let field = room_terrain(seed, cell);
            for y in [-12., -6., 0., 6., 12.] {
                for x in [-12., -6., 0., 6., 12.] {
                    let (h, normal) = field.height_at([x, y]).unwrap();
                    assert!(
                        h < BASIN.level() - living::SWIM_DEPTH && collide::walkable(normal),
                        "{cell:?} ({x},{y}) {h}"
                    );
                }
            }
            let boss = boss_room(seed, hood_of(cell));
            assert!(!offshore_room(seed, boss));
            assert!(!room_ramps(seed, boss).is_empty());
        }
        let south = (6, 8);
        let north = (6, 9);
        assert!(offshore_edge(seed, south, (0, 1)) && offshore_edge(seed, north, (0, -1)));
        assert_ne!(open_sides(seed, south) & 4, 0);
        assert_ne!(open_sides(seed, north) & 8, 0);
        let a = room_terrain(seed, south);
        let b = room_terrain(seed, north);
        for x in [-14., -8., 0., 8., 14.] {
            for offset in [-1., 0., 1.] {
                let (h, n) = a.height_at([x, arena::HALF + offset]).unwrap();
                let (joined, _) = b.height_at([x, -arena::HALF + offset]).unwrap();
                assert_eq!(h.to_bits(), joined.to_bits(), "lane {x}, overlap {offset}");
                assert!(
                    h < BASIN.level() - living::SWIM_DEPTH && collide::walkable(n),
                    "lane {x}, overlap {offset}: {h}"
                );
            }
        }
        // A seed or signed corner cache replacement cannot leak between worlds.
        let expected = offshore_room(seed, (-11, -12));
        let _ = offshore_room(seed.wrapping_add(1), (-11, -12));
        let _ = offshore_room(seed, (5, -12));
        assert_eq!(expected, offshore_room(seed, (-11, -12)));
        assert!(!offshore_edge(seed, (0, 0), (0, 1)));
    }

    #[test]
    fn ocean_foundations_keep_dry_footings_inside_irregular_shoals() {
        let mut dry = 0;
        let mut irregular = 0;
        let water = BASIN.level() + distributed_game_world::ecology::MAX_RISE;
        // The old fixture also covered land pads in pure ocean, which
        // intentionally no longer exist. The protected ruins and coastal
        // headlands still need the same precise footing and eroded contour.
        for cell in [
            (6, 8),
            (-7, -12),
            (8, 6),
            (6, 11),
            (-9, -12),
            (-10, -10),
            (-13, -12),
        ] {
            let ground = room_terrain(DEFAULT_SEED, cell);
            for o in room_obstacles(DEFAULT_SEED, cell).1 {
                let marine = survey(DEFAULT_SEED, cell, o.x, o.y).sea;
                if marine < 0.66 || arena::HALF - o.x.abs().max(o.y.abs()) < o.r + 5. {
                    continue;
                }
                let mut contour = Vec::new();
                for (dx, dy) in RING8 {
                    let p = [o.x + dx * (o.r + 0.4), o.y + dy * (o.r + 0.4)];
                    let (height, normal) = ground.height_at(p).unwrap();
                    assert!(height > water + 0.10 && collide::walkable(normal));
                    dry += 1;
                    let edge = (0..=16).find_map(|i| {
                        let r = o.r + 0.5 + i as f32 * 0.25;
                        ground
                            .height_at([o.x + dx * r, o.y + dy * r])
                            .and_then(|(h, n)| {
                                assert!(collide::walkable(n));
                                (h < water).then_some(r)
                            })
                    });
                    if let Some(edge) = edge {
                        contour.push(edge);
                    }
                }
                if contour.len() == RING8.len() {
                    let min = contour.iter().copied().fold(f32::INFINITY, f32::min);
                    let max = contour.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    irregular += usize::from(max - min >= 0.5);
                }
            }
        }
        assert!(dry >= 32, "{dry} dry footing checks");
        assert!(irregular >= 2, "{irregular} irregular islands");
    }
}
