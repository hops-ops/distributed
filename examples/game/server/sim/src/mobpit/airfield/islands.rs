//! Kestrel Sound. The renderer samples this same height mesh once at load.
//! A coast, a runway and a mountain landing site share one vertical datum.
use crate::grid::{mix, unit};

pub mod west;

pub const SEA: f32 = -4.;
pub const GRID: f32 = 6.;
pub const NEAR: i32 = 234;
pub const OUTER: i32 = NEAR + 100;
pub const COAST: i32 = OUTER + 46;
const CHANNEL: f32 = 18.;
const OVER_WATER: i32 = 216;
const COASTAL: i32 = 208;
pub const WEST: i32 = COAST + OVER_WATER + COASTAL;
const DEEP: f32 = 54.;
const EAST_BOUNDARY: f32 = NEAR as f32 * GRID + (OUTER - NEAR) as f32 * CHANNEL;
const WEST_BOUNDARY: f32 = EAST_BOUNDARY + OVER_WATER as f32 * DEEP;
pub const EXTENSION: f32 = OVER_WATER as f32 * DEEP + COASTAL as f32 * CHANNEL;

/// The new edge is 15,408 m west of the previous one. A finer band at
/// either coast leaves 54 m cells for the intervening strait.
pub fn easting(index: i32) -> f32 {
    if index >= -OUTER {
        return axis(index);
    }
    let i = -index - OUTER;
    let edge = (i - OVER_WATER - COASTAL).max(0) as f32;
    -EAST_BOUNDARY
        - i.min(OVER_WATER) as f32 * DEEP
        - (i - OVER_WATER).max(0) as f32 * CHANNEL
        - 1.24 * edge * edge
}

pub fn west_post_index(x: f32) -> usize {
    if x >= -EAST_BOUNDARY {
        return (WEST - COAST) as usize + post_index(x);
    }
    let ocean = (-x - EAST_BOUNDARY).min(WEST_BOUNDARY - EAST_BOUNDARY);
    let shelf = (-x - WEST_BOUNDARY).max(0.);
    (WEST - OUTER - (ocean / DEEP) as i32 - (shelf / CHANNEL) as i32) as usize
}

fn longitude(x: f32) -> (f32, f32) {
    if (-WEST_BOUNDARY..-EAST_BOUNDARY).contains(&x) {
        (
            ((x + EAST_BOUNDARY) / DEEP).floor() * DEEP - EAST_BOUNDARY,
            DEEP,
        )
    } else {
        cell(x)
    }
}

/// Closely spaced posts near the apron, a coarser shelf on the outer
/// islands and a progressively wider skirt beyond the flying area.
pub fn axis(index: i32) -> f32 {
    let i = index.abs();
    let extra = (i - OUTER).max(0) as f32;
    index.signum() as f32
        * (i.min(NEAR) as f32 * GRID + (i - NEAR).max(0) as f32 * CHANNEL + 1.24 * extra * extra)
}

fn cell(x: f32) -> (f32, f32) {
    let edge = NEAR as f32 * GRID;
    let stride = if x >= edge || x < -edge {
        CHANNEL
    } else {
        GRID
    };
    ((x / stride).floor() * stride, stride)
}
/// Index of an existing grid post inside the 6 m and 18 m terrain bands.
pub fn post_index(x: f32) -> usize {
    let d = x.abs();
    let near = GRID * NEAR as f32;
    let i = d.min(near) / GRID + (d - near).max(0.) / CHANNEL;
    (COAST + i.copysign(x) as i32) as usize
}

pub const STRIP: [f32; 4] = [0., -8., 432., 8.];
pub const APRON: [f32; 4] = [-44., -22., 26., 16.];
pub const RIDGE: [f32; 3] = [-594., 546., 162.];
pub const NORTH: [f32; 4] = [594., 336., 612., 684.];
pub const NORTH_HEIGHT: f32 = 18.;
pub const EAST: [f32; 4] = [2070., -10., 2610., 10.];
pub const EAST_HEIGHT: f32 = 24.;
pub const LIGHTHOUSE: [f32; 3] = [-2178., -1278., 63.];

/// A footprint in game XY and the height of the roof, in metres.
#[derive(Clone, Copy)]
pub struct Building {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub height: f32,
}

impl Building {
    pub fn distance(&self, x: f32, y: f32) -> f32 {
        let dx = (x - self.center[0]).abs() - self.half[0];
        let dy = (y - self.center[1]).abs() - self.half[1];
        dx.max(dy)
    }
}

pub const HANGARS: [Building; 10] = [
    Building {
        center: [-30., 28.],
        half: [13., 8.],
        height: 7.8,
    },
    Building {
        center: [-1., 32.],
        half: [12., 8.],
        height: 7.2,
    },
    Building {
        center: [24., 24.],
        half: [3.8, 3.8],
        height: 16.8,
    },
    Building {
        center: [-42., -10.],
        half: [5., 10.],
        height: 5.4,
    },
    Building {
        center: [630., 510.],
        half: [8., 14.],
        height: 7.8,
    },
    Building {
        center: [2340., 39.],
        half: [18., 10.],
        height: 9.6,
    },
    Building {
        center: [-8334., 904.],
        half: [11., 8.],
        height: 8.7,
    },
    Building {
        center: [-16390., 1723.],
        half: [16., 9.],
        height: 11.1,
    },
    Building {
        center: [-16266., 1723.],
        half: [15., 9.],
        height: 9.3,
    },
    Building {
        center: [-16230., 1703.],
        half: [3.8, 3.8],
        height: 16.8,
    },
];

// Shared parked-equipment footprints. A low pass, a pilot on foot and
// the orbit camera must all hit the same service vehicles.
pub const FUELER: Building = Building {
    center: [-5.6, 14.63],
    half: [3.44, 1.08],
    height: 2.76,
};
pub const TUG: Building = Building {
    center: [14.4, 14.61],
    half: [3.07, 0.88],
    height: 2.19,
};
pub const LOCKER: Building = Building {
    center: [-12.72, 14.78],
    half: [1.65, 0.93],
    height: 1.55,
};

/// Other solid silhouettes approached on a low pass.
pub const SOCKS: [[f32; 3]; 5] = [
    [48., 14., 0.],
    [622., 383., NORTH_HEIGHT],
    [2150., 19., EAST_HEIGHT],
    [-8180., 886., west::BREAKWATER_DECK],
    [-16037., 1643., west::DECK],
];

const fn windsock(at: [f32; 3]) -> Building {
    Building {
        center: [at[0], at[1]],
        half: [0.13, 0.13],
        height: 7.35,
    }
}

pub const STRUCTURES: [Building; 14] = [
    FUELER,
    TUG,
    LOCKER,
    Building {
        center: [RIDGE[0] + 10., RIDGE[1] + 8.],
        half: [0.55, 0.55],
        height: 26.,
    },
    Building {
        center: [RIDGE[0] - 8., RIDGE[1] + 10.],
        half: [3., 1.65],
        height: 3.2,
    },
    Building {
        center: [LIGHTHOUSE[0] - 12., LIGHTHOUSE[1] + 9.],
        half: [3.1, 3.1],
        height: 24.,
    },
    Building {
        center: [LIGHTHOUSE[0] + 8., LIGHTHOUSE[1] + 12.],
        half: [5., 3.6],
        height: 4.5,
    },
    windsock(SOCKS[0]),
    windsock(SOCKS[1]),
    windsock(SOCKS[2]),
    windsock(SOCKS[3]),
    windsock(SOCKS[4]),
    west::TERMINAL,
    west::BEACON,
];

fn fade(v: f32) -> f32 {
    let t = v.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn noise(seed: u32, x: f32, y: f32, scale: f32) -> f32 {
    let (a, b) = (x / scale, y / scale);
    let (i, j) = (a.floor() as i32, b.floor() as i32);
    let t = fade(a - i as f32);
    let sample = |x, y| unit(mix(seed, 29138, x, y));
    let row = |j| sample(i, j) * (1. - t) + sample(i + 1, j) * t;
    let s = fade(b - j as f32);
    row(j) * (1. - s) + row(j + 1) * s
}

fn shelf(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
    let a = (x - cx) / rx;
    let b = (y - cy) / ry;
    (1. - a * a - b * b).max(0.)
}

fn terrace(x: f32, y: f32, rect: [f32; 4], width: f32) -> f32 {
    let d = (rect[0] - x)
        .max(x - rect[2])
        .max(rect[1] - y)
        .max(y - rect[3]);
    1. - fade(d / width)
}

/// Height of one grid post. Warp the coast independently of the ridges.
/// Keep the approach clear all the way to the end of each strip.
pub fn post(seed: u32, x: f32, y: f32) -> f32 {
    if x < -EAST_BOUNDARY {
        return west::post(seed, x, y);
    }
    let home = terrace(x, y, [-60., -30., 456., 42.], 66.);
    if home == 1. {
        return 0.;
    }
    let outpost = terrace(x, y, [570., 300., 654., 720.], 72.);
    if outpost == 1. {
        return NORTH_HEIGHT;
    }
    // A full straight-in approach across the channel from Kestrel.
    let east = terrace(x, y, [1998., -36., 2664., 54.], 118.);
    if east == 1. {
        return EAST_HEIGHT;
    }
    let cape = terrace(x, y, [-2196., -1296., -2160., -1260.], 82.);
    if cape == 1. {
        return LIGHTHOUSE[2];
    }
    let peak = terrace(
        x,
        y,
        [
            RIDGE[0] - 12.,
            RIDGE[1] - 12.,
            RIDGE[0] + 12.,
            RIDGE[1] + 12.,
        ],
        60.,
    );
    if peak == 1. {
        return RIDGE[2];
    }
    let broad = noise(seed, x, y, 192.);
    let middle = noise(seed, x + 41., y, 84.);
    let fine = noise(seed, x, y, 32.);
    let crag = noise(seed, x, y, 14.);
    let rock = 0.50 * broad + 0.29 * middle + 0.16 * fine + 0.05 * crag;
    let u = x + (middle - 0.5) * 84. + (fine - 0.5) * 26.;
    let v = y + (broad - 0.5) * 93. + (crag - 0.5) * 8.;
    let local = shelf(u, v, 95., 0., 530., 254.) * 36.
        + shelf(u, v, -346., -145., 318., 301.) * 48.
        + shelf(u, v, -606., 540., 441., 359.) * 173.
        + shelf(u, v, 607., 530., 241., 427.) * 63.
        + shelf(u, v, 894., -523., 217., 315.) * 103.
        + shelf(u, v, -467., -820., 427., 254.) * 136.
        + shelf(u, v, 85., -663., 179., 102.) * 37.;
    // Keep low islands and skerries separated by long sight lines to sea.
    let outer = shelf(u, v, 2360., 46., 538., 324.) * 77.
        + shelf(u, v, 2085., 352., 321., 398.) * 162.
        + shelf(u, v, -2176., -1289., 468., 277.) * 101.
        + shelf(u, v, -1780., -1040., 185., 145.) * 31.
        + shelf(u, v, 675., -2234., 406., 508.) * 218.
        + shelf(u, v, 1094., -2074., 232., 458.) * 79.
        + shelf(u, v, -268., 1860., 471., 287.) * 96.
        + shelf(u, v, 556., 2240., 361., 144.) * 63.
        + shelf(u, v, -1950., 1482., 610., 383.) * 247.
        + shelf(u, v, -1612., 110., 178., 446.) * 88.
        + shelf(u, v, 1670., -1160., 178., 270.) * 52.;
    let ridge = (1. - (2. * rock - 1.).abs()).max(0.);
    let floor = -22. + (rock - 0.53) * 37. + (fine - 0.5) * 4.;
    let mut h = floor + (local + outer) * (0.46 + 0.68 * ridge * ridge);
    if x.abs().max(y.abs()) > 2800. {
        // Broken ranges across the straits. The valleys reach below
        // sea level so the horizon retains gaps even from the cockpit.
        let a = x + (noise(seed, x, y, 616.) - 0.5) * 412.;
        let b = y + (noise(seed, y, x, 736.) - 0.5) * 480.;
        let range = shelf(a, b, -2300., 4020., 3180., 1160.) * 840.
            + shelf(a, b, 1820., 4600., 1760., 1090.) * 620.
            + shelf(a, b, -4640., -1500., 1200., 2970.) * 1020.
            + shelf(a, b, 4240., -2670., 1310., 2320.) * 766.
            + shelf(a, b, 2140., -4720., 2240., 1200.) * 518.
            + shelf(a, b, 4200., 1840., 962., 1040.) * 480.;
        let fold = noise(seed, x + 751., y, 715.) * 0.73 + noise(seed, x, y + 410., 392.) * 0.27;
        let crest = (1. - (2. * fold - 1.).abs()).max(0.);
        let edge = fade((x.abs().max(y.abs()) - 2800.) / 520.);
        h += edge * range * (0.22 + 0.84 * crest * crest + (broad - 0.5) * 0.125);
    }
    h = h * (1. - cape) + LIGHTHOUSE[2] * cape;
    h = h * (1. - east) + EAST_HEIGHT * east;
    h *= 1. - home;
    h = h * (1. - outpost) + NORTH_HEIGHT * outpost;
    h * (1. - peak) + RIDGE[2] * peak
}

/// Barycentric interpolation against the actual triangles, including the
/// diagonal. Both wheels and skids touch the same surface seen by the pilot.
pub fn terrain(seed: u32, x: f32, y: f32) -> f32 {
    interpolate(x, y, |a, b| post(seed, a, b))
}

/// The wheel, wing and rotor probes for one tick share most of their
/// triangle vertices. Keep a small, stack-local table for that footprint.
/// All three grid spacings are odd multiples of GRID, so adjacent posts
/// within a band occupy separate slots. Always compare both coordinates.
pub(super) fn patch(seed: u32) -> impl FnMut(f32, f32) -> f32 {
    let mut cache = [[f32::NAN; 3]; 16];
    move |x, y| {
        interpolate(x, y, |a, b| {
            let index = |v: f32| ((v / GRID) as i32 & 3) as usize;
            let entry = &mut cache[index(a) + 4 * index(b)];
            if entry[0] != a || entry[1] != b {
                *entry = [a, b, post(seed, a, b)];
            }
            entry[2]
        })
    }
}

/// Sample the same triangles from an existing chart or the procedural posts.
pub fn interpolate(x: f32, y: f32, mut sample: impl FnMut(f32, f32) -> f32) -> f32 {
    let (a, width) = longitude(x);
    let (b, height) = cell(y);
    let (u, v) = ((x - a) / width, (y - b) / height);
    let mut h = |dx, dy| sample(a + width * dx, b + height * dy);
    if u + v <= 1. {
        // Interpolate differences so the flat parts of a strip stay
        // exactly at deck height even near a triangle boundary.
        let base = h(0., 0.);
        base + (h(1., 0.) - base) * u + (h(0., 1.) - base) * v
    } else {
        let base = h(1., 1.);
        base + (h(1., 0.) - base) * (1. - v) + (h(0., 1.) - base) * (1. - u)
    }
}

pub fn paved(x: f32, y: f32) -> bool {
    [
        APRON,
        STRIP,
        NORTH,
        EAST,
        west::BREAKWATER,
        west::COPPERCROSS,
        west::RAMP,
        west::TAXI,
    ]
    .iter()
    .any(|&[l, b, r, t]| x >= l && x <= r && y >= b && y <= t)
        || [RIDGE, LIGHTHOUSE]
            .iter()
            .any(|p| (x - p[0]).abs().max((y - p[1]).abs()) < 9.)
}

/// One possible tree per square. A seed determines its position and
/// scale. Collision queries only need to visit the nearest few squares.
pub const GROVE: f32 = 8.;
pub const GROVE_RADIUS: i32 = 350;
pub const WEST_GROVE: i32 = 2214;
pub fn pine(seed: u32, i: i32, j: i32) -> Option<[f32; 4]> {
    pine_on(seed, i, j, |x, y| terrain(seed, x, y))
}

/// Use a precomputed height chart when scattering the entire forest.
pub fn pine_on(
    seed: u32,
    i: i32,
    j: i32,
    height: impl FnOnce(f32, f32) -> f32,
) -> Option<[f32; 4]> {
    let western = (-WEST_GROVE..-GROVE_RADIUS).contains(&i) && j.abs() < GROVE_RADIUS;
    if !western && i.abs().max(j.abs()) >= GROVE_RADIUS {
        return None;
    }
    let key = mix(seed, 18239, i, j);
    let x = (i as f32 + 0.1 + 0.8 * unit(key)) * GROVE;
    let y = (j as f32 + 0.1 + 0.8 * unit(key.rotate_left(11))) * GROVE;
    if western && west::cleared(x, y)
        || (-95. ..530.).contains(&x) && (-44. ..60.).contains(&y)
        || (548. ..678.).contains(&x) && (256. ..754.).contains(&y)
        || (1935. ..2760.).contains(&x) && (-70. ..87.).contains(&y)
        || [RIDGE, LIGHTHOUSE]
            .iter()
            .any(|p| (x - p[0]).abs().max((y - p[1]).abs()) < 31.)
        || unit(key.rotate_left(17)) > 0.13 + noise(seed, x, y, 92.) * 0.92
    {
        return None;
    }
    let z = height(x, y);
    if !(0.5..140.).contains(&z) {
        return None;
    }
    let height = (6.2 + unit(key.rotate_left(23)) * 11.8) * (1. - 0.54 * fade((z - 74.) / 67.));
    Some([x, y, z, height])
}

/// A wreck can come to rest on a building, but not on a treetop or
/// antenna. The roof belongs to the obstacle, not the walkable terrain.
pub fn wreck_surface(seed: u32, x: f32, y: f32) -> f32 {
    let mut top = terrain(seed, x, y).max(SEA);
    for b in HANGARS.iter().chain(&STRUCTURES) {
        if b.half[0].min(b.half[1]) >= 1. && b.distance(x, y) < 0. {
            top = top.max(terrain(seed, b.center[0], b.center[1]) + b.height);
        }
    }
    if west::near_market(x, y, 0.) {
        west::district(seed, |lots| {
            for lot in lots {
                if lot.shell.distance(x, y) < 0. {
                    top = top.max(west::DECK + lot.shell.height);
                }
            }
        });
    }
    top
}

pub fn solid(seed: u32, x: f32, y: f32, z: f32, r: f32) -> bool {
    obstacles(seed, [x, y, z], r, |_, _, _, _| true)
}

/// Visit obstacles overlapping the query footprint, starting at its
/// lowest point. Provide the closest offset, top and tree radius for
/// a second test against a tilted surface such as the rotor disk.
pub(super) fn obstacles(
    seed: u32,
    [x, y, z]: [f32; 3],
    r: f32,
    mut intersects: impl FnMut(f32, f32, f32, f32) -> bool,
) -> bool {
    let mut building = |b: &Building, top: f32| {
        if z >= top {
            return false;
        }
        let dx = b.center[0] - x;
        let dy = b.center[1] - y;
        intersects(
            dx - dx.clamp(-b.half[0], b.half[0]),
            dy - dy.clamp(-b.half[1], b.half[1]),
            top,
            0.,
        )
    };
    if HANGARS.iter().chain(&STRUCTURES).any(|b| {
        b.distance(x, y) < r && building(b, terrain(seed, b.center[0], b.center[1]) + b.height)
    }) {
        return true;
    }
    if z < west::DECK + 32.
        && west::near_market(x, y, r)
        && west::district(seed, |lots| {
            lots.iter().any(|lot| {
                lot.shell.distance(x, y) < r && building(&lot.shell, west::DECK + lot.shell.height)
            })
        })
    {
        return true;
    }
    if z > 156. {
        return false;
    }
    // Only query grove cells touched by this footprint. Do the
    // horizontal test before generating the terrain under each pine.
    let reach = r + 1.05;
    let cells =
        |v: f32| ((v - reach) / GROVE).floor() as i32..=((v + reach) / GROVE).floor() as i32;
    let bed = |tx: f32, ty: f32| {
        if (x - tx) * (x - tx) + (y - ty) * (y - ty) < reach * reach {
            terrain(seed, tx, ty)
        } else {
            SEA
        }
    };
    for a in cells(x) {
        for b in cells(y) {
            if let Some([tx, ty, base, h]) = pine_on(seed, a, b, bed) {
                let radius = if z < base + 1.6 { 0.22 } else { 1.05 };
                if z < base + h
                    && (x - tx) * (x - tx) + (y - ty) * (y - ty) < (r + radius) * (r + radius)
                    && intersects(tx - x, ty - y, base + h, radius)
                {
                    return true;
                }
            }
        }
    }
    false
}
