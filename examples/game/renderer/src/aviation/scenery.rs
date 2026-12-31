//! One continuous terrain sheet. Inside the operations area its triangles
//! are identical to the authority's collision sampler. The outer rows widen
//! towards the horizon. Scatter is a compact GPU instance table.
use super::*;
use distributed_game_three::visibility::{Bounds, GridMeshlet};
use game_sim::mobpit::airfield::islands::*;
mod headlands;
mod market;
pub use market::coppercross;
pub mod ridges;

// One 9 by 9 vertex grid supplies every dry patch,
// with a one-post overlap at the edge for a watertight triangle seam.
pub const WIDTH: usize = (WEST + COAST + 1) as usize;
pub const HEIGHT: usize = (2 * COAST + 1) as usize;
const TILE: usize = GridMeshlet::EDGE;
pub const PATCHES: usize = ((WIDTH - 1) / TILE) * ((HEIGHT - 1) / TILE);
pub const CHART_SAMPLES: usize = WIDTH * HEIGHT;
pub const TREE_LIMIT: usize = 180_224;
pub const SHADOW_PAGES: usize = 1280;
const _: () = assert!((WIDTH - 1).is_multiple_of(TILE) && (HEIGHT - 1).is_multiple_of(TILE));

/// The only CPU samples are collision data the pilot can interact with.
/// WebGPU expands the shared grid, generates normals and horizon lighting,
/// and populates the grass, canopy shadows and visible tree geometry.
pub struct Survey {
    pub posts: Vec<f32>,
    pub patches: Vec<u32>,
    pub trees: Vec<[f32; 4]>,
    pub groves: Groves,
}

/// Two vectors per occluder, stored after the last visible tree. Keep the
/// tree instance range unchanged. The shadow bake consumes both arrays.
pub fn structures(seed: u32) -> Vec<[[f32; 4]; 2]> {
    let mut shapes = Vec::new();
    let mut push = |b: &Building, deck: f32, round: bool| {
        let [x, y] = b.center;
        shapes.push([
            [x, deck, -y, b.height],
            [b.half[0], b.half[1], f32::from(round), 0.],
        ]);
    };
    for b in HANGARS.iter().chain(&STRUCTURES) {
        // Leave small airfield signs and service equipment to the
        // near shadow map. They are smaller than a texel at altitude.
        if b.half[0].min(b.half[1]) < 1.5 || b.height < 3. {
            continue;
        }
        let [x, y] = b.center;
        let tower = b.half[0] == b.half[1] && b.height > 12.;
        push(b, terrain(seed, x, y), tower);
    }
    west::district(seed, |lots| {
        for lot in lots {
            push(&lot.shell, west::DECK, false);
        }
    });
    shapes
}

/// A prefix sum per longitude column. Keep the trees resident and
/// submit one contiguous section of their instance table on each frame.
#[derive(Default)]
pub struct Groves(Vec<(f32, u32)>);

impl Groves {
    pub fn visible(&self, x: f32) -> std::ops::Range<u32> {
        const FAR: f32 = 4600.;
        let n = self.0.partition_point(|(edge, _)| *edge <= x - FAR);
        let m = self.0.partition_point(|(edge, _)| *edge < x + FAR);
        let start = self.0.get(n.saturating_sub(1)).map_or(0, |v| v.1);
        let end = self
            .0
            .get(m.min(self.0.len().saturating_sub(1)))
            .map_or(0, |v| v.1);
        start..end
    }
}

impl Survey {
    /// Axis spacing changes twice across the islands. Use the physical
    /// coordinates of the tile corners and every post inside its footprint.
    pub fn patch_bounds(&self) -> impl ExactSizeIterator<Item = Bounds> + '_ {
        self.patches.iter().map(|&id| {
            let [x, y] = [(id & 65535) as usize, (id >> 16) as usize];
            let east = |i: usize| f64::from(easting(i as i32 - WEST));
            let north = |j: usize| f64::from(axis(j as i32 - COAST));
            let mut low = f32::INFINITY;
            let mut high = f32::NEG_INFINITY;
            for row in y..=y + TILE {
                let i = row * WIDTH + x;
                for &height in &self.posts[i..=i + TILE] {
                    low = low.min(height);
                    high = high.max(height);
                }
            }
            Bounds {
                min: [east(x), f64::from(low), -north(y + TILE)].map(|v| v - 0.01),
                max: [east(x + TILE), f64::from(high), -north(y)].map(|v| v + 0.01),
            }
        })
    }

    /// forest.wgsl turns and stretches a 0.247 radius crown by up to
    /// 1.654, then bends it by less than 0.056 of the full height. Include
    /// the trunk below ground and guard the outer chart against rounding.
    pub fn tree_bounds(&self) -> impl ExactSizeIterator<Item = Bounds> + '_ {
        self.trees.iter().map(|tree| {
            let [x, y, z, h] = tree.map(f64::from);
            let radius = 0.48 * h + 0.01;
            Bounds {
                min: [x - radius, y - 0.03 * h - 0.01, z - radius],
                max: [x + radius, y + h + 0.01, z + radius],
            }
        })
    }
}

pub fn survey(seed: u32) -> Survey {
    let east = |i: usize| easting(i as i32 - WEST);
    let north = |i: usize| axis(i as i32 - COAST);
    let mut posts = Vec::with_capacity(CHART_SAMPLES);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            posts.push(post(seed, east(x), north(y)));
        }
    }
    let mut patches = Vec::with_capacity(PATCHES);
    let mut trees = Vec::new();
    // Each candidate sees the exact three vertices already computed
    // above. Skip repeated generation of those coastline samples.
    let read = |x, y| posts[post_index(y) * WIDTH + west_post_index(x)];
    let height = |x, y| interpolate(x, y, read);
    // Within the grove both the 6 m and 18 m charts have patch
    // boundaries on whole 8 m planting cells. Each cell belongs to
    // exactly one patch. No scatter work on the open sea.
    let edge = |metres: f32, min: i32| {
        let slot = (metres / GROVE).clamp(min as f32, GROVE_RADIUS as f32);
        debug_assert_eq!(slot.fract(), 0.);
        slot as i32
    };
    let mut groves = Groves::default();
    for x in (0..WIDTH - 1).step_by(TILE) {
        groves.0.push((east(x), trees.len() as u32));
        for y in (0..HEIGHT - 1).step_by(TILE) {
            let dry = (y..=y + TILE).any(|row| {
                let start = row * WIDTH + x;
                posts[start..=start + TILE].iter().any(|&h| h >= SEA)
            });
            if !dry {
                continue;
            }
            patches.push(x as u32 | (y as u32) << 16);
            let first = edge(east(x), -WEST_GROVE);
            let last = edge(east(x + TILE), -WEST_GROVE);
            if first < last {
                for j in edge(north(y), -GROVE_RADIUS)..edge(north(y + TILE), -GROVE_RADIUS) {
                    for i in first..last {
                        if let Some([a, b, h, r]) = pine_on(seed, i, j, height) {
                            trees.push([a, h, -b, r]);
                        }
                    }
                }
            }
        }
    }
    groves.0.push((east(WIDTH - 1), trees.len() as u32));
    Survey {
        groves,
        posts,
        patches,
        trees,
    }
}

pub fn patch() -> Surface {
    let mut m = Surface::default();
    let side = TILE as u32 + 1;
    for y in 0..=TILE {
        for x in 0..=TILE {
            let id = m.point(v(x as f64, 0., y as f64), V::Y, PAINT, [0., 0.]);
            if x > 0 && y > 0 {
                m.indices
                    .extend([id - side - 1, id - side, id - 1, id - 1, id - side, id]);
            }
        }
    }
    m
}

pub fn water() -> Surface {
    let mut sea = Surface::default();
    let corner = |x: f64, z: f64| {
        v(
            12000. * x + f64::from(EXTENSION) * 0.5 * (x - 1.),
            SEA as f64,
            12000. * z,
        )
    };
    sea.panel(
        [
            corner(-1., 1.),
            corner(1., 1.),
            corner(1., -1.),
            corner(-1., -1.),
        ],
        Paint(0x244853, 35.),
    );
    sea
}

/// A clump of overlapping ribbons. The tip bends away from the root,
/// then the instance shader sets the height, wind and rotor response.
pub fn tuft() -> Surface {
    let mut m = Surface::default();
    for (i, (length, tint)) in [
        (0.93, 0x854200),
        (0.74, 0x173600),
        (1., 0x42bd00),
        (0.68, 0x989800),
    ]
    .into_iter()
    .enumerate()
    {
        let (s, c) = (i as f64 * 2.4).sin_cos();
        let axis = v(c, 0., s);
        let edge = v(-s, 0., c);
        let start = m.points.len() as u32 / 3;
        for (j, (y, width, bend)) in [
            (0., 0.012, 0.027),
            (0.57, 0.010, 0.043),
            (1., 0.0004, 0.103),
        ]
        .into_iter()
        .enumerate()
        {
            let at = V::Y * (y * length) + axis * bend;
            for sign in [-1., 1.] {
                m.point(
                    at + edge * (sign * width),
                    axis,
                    Paint(tint, 0.),
                    [sign as f32, y as f32],
                );
            }
            if j > 0 {
                let k = start + (j as u32 - 1) * 2;
                m.join([k, k + 1, k + 3, k + 2], false);
            }
        }
    }
    m
}

pub fn fir() -> Surface {
    let mut m = Surface::default();
    for i in 0..3 {
        let (s, c) = (PI * (i as f64) / 3.).sin_cos();
        let right = v(c, 0., s) * 0.238;
        m.panel([-right, right, right + V::Y, V::Y - right], PAINT);
    }
    // Crossed boughs disappear at the nadir. Close the crown with a
    // sloping whorl so overflying pilots see its top and sunward side.
    let crown = Paint(0x58664a, 2.);
    let peak = m.point(V::Y * 0.898, V::Y, crown, [0., 0.]);
    for i in 0..6 {
        let (s, c) = (TAU * i as f64 / 6.).sin_cos();
        let edge = v(c, 0., s);
        m.point(
            edge * 0.247 + V::Y * 0.31,
            edge + V::Y,
            crown,
            [c as f32, s as f32],
        );
        m.indices
            .extend([peak, peak + 1 + (i + 1) % 6, peak + 1 + i]);
    }
    m
}

pub const FLOOD_PAIRS: usize = 9;
pub struct Airport {
    pub terminal: Surface,
    pub lenses: Surface,
    pub floods: [[f32; 4]; FLOOD_PAIRS],
}

pub fn airport() -> Airport {
    let mut m = Surface::default();
    let mut guidance = lights::approaches(&mut m);
    let mut floods = Vec::with_capacity(FLOOD_PAIRS);
    let siding = Paint(0xb8bdb4, 30.);
    let roof = Paint(0x34424b, 30.);
    let curb = Paint(0x98968e, 31.);
    for (i, h) in HANGARS.iter().enumerate() {
        let door = Paint(
            [
                0x3f5961, 0x77868a, 0x536462, 0x4c5d66, 0x896453, 0x3f5964, 0x976a43, 0x284455,
                0x366361, 0x536462,
            ][i],
            30.,
        );
        let trim = if i == 1 || i == 5 { KEEL } else { STRIPE };
        let base = v(
            h.center[0] as f64,
            match i {
                4 => f64::from(NORTH_HEIGHT),
                5 => f64::from(EAST_HEIGHT),
                6 => f64::from(west::BREAKWATER_DECK),
                7..=9 => f64::from(west::DECK),
                _ => 0.,
            },
            -h.center[1] as f64,
        );
        if matches!(i, 2 | 9) {
            tower(&mut m, &mut guidance, base);
            continue;
        }
        let south = !(2..5).contains(&i);
        let (x, z) = if south {
            (V::X, V::Z)
        } else if i == 3 {
            (-V::Z, V::X)
        } else {
            (V::Z, -V::X)
        };
        let [w, d] = h.half.map(f64::from);
        let [w, d] = if south { [w, d] } else { [d, w] };
        let y = V::Y;
        let height = f64::from(h.height);
        let eave = height * 0.794;
        let p = |a: f64, b: f64, c: f64| base + x * a + y * b + z * c;
        floods.push(flood_pair(
            &mut m,
            &mut guidance,
            p(0., eave - 0.33, d + 0.45),
            x * (0.701 * w),
            z,
        ));
        m.oriented(
            p(0., eave * 0.5, 0.),
            [x * w * 2., y * eave, z * d * 2.],
            siding,
        );
        m.oriented(
            p(0., 0.23, 0.),
            [x * (2. * w + 0.16), y * 0.46, z * (2. * d + 0.16)],
            curb,
        );
        for sign in [-1., 1.] {
            let end = w * sign;
            m.oriented(
                p((w + 0.32) * 0.5 * sign, (height + eave) * 0.5, 0.),
                [
                    x * (w + 0.4) + y * ((eave - height) * sign),
                    y * 0.21,
                    z * (2. * d + 0.67),
                ],
                roof,
            );
            for c in [-d, d] {
                m.panel(
                    [
                        p(0., height, c),
                        p(end, eave, c),
                        p(end, eave - 0.1, c),
                        p(0., eave - 0.1, c),
                    ],
                    siding,
                );
            }
            // Braced gables, overhanging ridge cap and opaque skylight
            // frames. Real geometry catches the low, raking sun.
            for s in [-1., 1.] {
                let edge = s * (d + 0.37);
                m.oriented(
                    p(end * 0.508, (height + eave) * 0.5 - 0.036, edge),
                    [
                        x * (w + 0.51) + y * ((eave - height) * sign),
                        y * 0.264,
                        z * 0.091,
                    ],
                    DARK,
                );
                let ground = p(end + 0.15 * sign, 0.1, s * (d - 0.68));
                m.cylinder(ground, ground + y * (eave - 0.19), 0.081, 8, DARK);
                for j in 1..4 {
                    let fix = ground + y * (eave * 0.23 * j as f64);
                    m.cylinder(fix, fix + y * 0.052, 0.103, 8, ALLOY);
                }
            }
            for j in 0..5 {
                let q = d * (j as f64 * 0.38 - 0.76);
                let center = p(end * 0.36, height * 0.64 + eave * 0.36 + 0.132, q);
                let span = x * w * 0.42 + y * (eave - height) * 0.42 * sign;
                m.oriented(center, [span, y * 0.115, z * d * 0.216], INK);
                m.oriented(
                    center + y * 0.064,
                    [span * 0.956, y * 0.014, z * d * 0.191],
                    Paint(0x7d9ea6, 33.),
                );
                for k in [-1., 0., 1.] {
                    m.oriented(
                        center + y * 0.08 + span * (k * 0.252),
                        [x * 0.056, y * 0.037, z * d * 0.216],
                        DARK,
                    );
                }
            }
            m.oriented(
                p(end + 0.32 * sign, eave - 0.166, 0.),
                [x * 0.22, y * 0.21, z * (2. * d + 0.52)],
                ALLOY,
            );
            for j in -2..=2 {
                let c = d * j as f64 * 0.389;
                m.oriented(
                    p(end + 0.079 * sign, eave * 0.48, c),
                    [x * 0.108, y * (eave * 0.966), z * 0.139],
                    DARK,
                );
            }
            m.oriented(
                p(end * 0.436, eave * 0.454, d + 0.034),
                [x * w * 0.863, y * eave * 0.901, z * 0.142],
                door,
            );
            m.oriented(
                p(end * 0.96, eave * 0.5, d + 0.094),
                [x * 0.187, y * eave, z * 0.192],
                INK,
            );
            for j in 1..=7 {
                let at = end * (j as f64 / 8.49);
                m.oriented(
                    p(at, eave * 0.661, d + 0.129),
                    [x * w * 0.112, y * 0.726, z * 0.063],
                    INK,
                );
                m.oriented(
                    p(at, eave * 0.661, d + 0.17),
                    [x * w * 0.096, y * 0.58, z * 0.047],
                    Paint(0x436278, 33.),
                );
                m.oriented(
                    p(at, eave * 0.661, d + 0.202),
                    [x * 0.034, y * 0.64, z * 0.035],
                    ALLOY,
                );
                m.oriented(
                    p(at + sign * w * 0.055, eave * 0.452, d + 0.136),
                    [x * 0.063, y * eave * 0.9, z * 0.052],
                    DARK,
                );
                m.oriented(
                    p(end + sign * 0.028, eave * 0.72, d * (j as f64 / 4. - 1.)),
                    [x * 0.11, y * 0.84, z * d * 0.214],
                    INK,
                );
            }
            m.oriented(
                p(end * 0.87, eave * 0.448, d + 0.154),
                [x * 0.147, y * (0.907 * eave), z * 0.18],
                INK,
            );
            m.oriented(
                p(end * 0.5, 0.135, d + 0.178),
                [x * w * 0.726, y * 0.152, z * 0.142],
                DARK,
            );
            m.oriented(
                p(end * 0.915, 1.019, d + 0.125),
                [x * w * 0.078, y * 2.028, z * 0.189],
                trim,
            );
            m.oriented(
                p(end * 0.915, 1.476, d + 0.233),
                [x * w * 0.054, y * 0.441, z * 0.045],
                Paint(0x697b85, 33.),
            );
            m.oriented(
                p(end * 0.91, 0.967, d + 0.249),
                [x * 0.207, y * 0.047, z * 0.053],
                ALLOY,
            );
            m.oriented(
                p(end * 0.918, 2.164, d + 0.224),
                [x * 0.416, y * 0.134, z * 0.12],
                GREEN,
            );
            m.oriented(
                p(end * 0.78, eave * 0.94, d + 0.28),
                [x * 1.27, y * 0.104, z * 0.44],
                DARK,
            );
            m.oriented(
                p(end * 0.78, eave * 0.91, d + 0.32),
                [x * 1.13, y * 0.048, z * 0.323],
                WHITE,
            );
        }
        m.oriented(
            p(0., eave, d + 0.18),
            [x * w * 1.96, y * 0.242, z * 0.24],
            trim,
        );
        m.oriented(
            p(0., height + 0.123, 0.),
            [x * 0.311, y * 0.168, z * (2. * d + 0.83)],
            ALLOY,
        );
        for f in [0.836, 0.879] {
            m.oriented(
                p(0., eave * f, d + 0.208),
                [x * (w * 1.781), y * 0.068, z * 0.189],
                DARK,
            );
        }
        m.oriented(
            p(0., eave * 0.415, d + 0.19),
            [x * 0.223, y * eave * 0.831, z * 0.11],
            INK,
        );
        if i == 1 || i == 5 {
            m.oriented(
                p(0., eave + 0.29, d + 0.32),
                [x * 6.2, y * 0.854, z * 0.152],
                INK,
            );
            m.stencil(
                "KESTREL",
                p(0.33, eave + 0.285, d + 0.414),
                x,
                y,
                0.48,
                PAINT,
            );
            // Echo the flight wing insignia on the main doors.
            for s in [-1., 1.] {
                let center = p(-2.146, eave + 0.292, d + 0.431);
                let wing = |a, b| center + x * (a * s) + y * b;
                m.panel(
                    [
                        wing(0., -0.251),
                        wing(0.309, 0.186),
                        wing(0.113, 0.186),
                        wing(0., -0.024),
                    ],
                    CAUTION,
                );
                m.panel(
                    [
                        wing(0.189, 0.057),
                        wing(0.441, 0.057),
                        wing(0.535, 0.186),
                        wing(0.234, 0.186),
                    ],
                    CAUTION,
                );
            }
        }
        m.stencil(
            &format!("0{}", i + 1),
            p(-0.35 * w, eave * 0.369, d + 0.216),
            x,
            y,
            1.69,
            PAINT,
        );
        for k in -3..=3 {
            if k == 0 {
                continue;
            }
            let a = p(k as f64 * w * 0.30, 0., d + 0.68);
            m.cylinder(a, a + y * 0.83, 0.108, 10, CAUTION);
            m.cylinder(a + y * 0.42, a + y * 0.61, 0.115, 10, INK);
        }
    }
    apron::furnish(&mut m);
    // Apron and taxiway lights live in the same transparent draw as
    // the angular approach lenses. Their bulbs are part of the solid mesh.
    for side in [-1., 1.] {
        let blue = Paint(0x2587ea, 14.);
        for i in 0..=6 {
            let x = -42. + i as f64 * 10.;
            let z = if side > 0. { 22.3 } else { -16.3 };
            lamp(&mut m, &mut guidance, v(x, 0., z), blue);
        }
        for i in 0..=3 {
            let z = -1636. - i as f64 * 9.4;
            lamp(
                &mut m,
                &mut guidance,
                v(-16320. + side * 10.25, west::DECK.into(), z),
                blue,
            );
        }
    }
    for slot in [0, 2] {
        let stand = game_sim::mobpit::airfield::HOME[slot];
        pad_lights(&mut m, &mut guidance, [stand.x, stand.y, stand.z]);
    }
    pad_lights(&mut m, &mut guidance, west::PAD);
    // Two lights on the lip of the projecting Coppercross canopy.
    let [x, y] = west::TERMINAL.center.map(f64::from);
    floods.push(flood_pair(
        &mut m,
        &mut guidance,
        v(x, f64::from(west::DECK) + 3.47, -y + 12.49),
        V::X * 5.4,
        V::Z,
    ));
    let [x, y] = west::BEACON.center.map(f64::from);
    mast(
        &mut m,
        &mut guidance,
        v(x, west::BREAKWATER_DECK.into(), -y),
        west::BEACON.height.into(),
    );
    headlands::build(&mut m, &mut guidance);
    // Wind cone and fabric ribs. Its free end waves in the vertex shader.
    for sock in SOCKS {
        wind_cone(&mut m, &mut guidance, sock);
    }
    Airport {
        terminal: m,
        lenses: guidance,
        floods: floods
            .try_into()
            .expect("pair for each hangar and arrivals"),
    }
}

/// One centre and signed half span per pair. Negative spans run north
/// to south. The spot lights use these same positions on all surfaces.
fn flood_pair(m: &mut Surface, lenses: &mut Surface, at: V, span: V, out: V) -> [f32; 4] {
    let right = span.normalize();
    for sign in [-1., 1.] {
        let fixture = at + span * sign;
        m.oriented(
            fixture - out * 0.21,
            [right * 0.11, V::Y * 0.091, out * 0.39],
            DARK,
        );
        m.oriented(fixture, [right * 0.78, V::Y * 0.132, out * 0.31], INK);
        let bulb = fixture - V::Y * 0.073 + out * 0.051;
        m.oriented(bulb, [right * 0.69, V::Y * 0.033, out * 0.229], WHITE);
        lights::halo(lenses, bulb - V::Y * 0.02, Paint(0xffda91, 16.));
    }
    [
        at.x as f32,
        at.y as f32,
        at.z as f32,
        (span.x.abs() - span.z.abs()) as f32,
    ]
}

fn pad_lights(m: &mut Surface, lenses: &mut Surface, [x, y, z]: [f32; 3]) {
    let deck = v(x.into(), z.into(), -f64::from(y));
    for k in 0..12 {
        let (s, c) = (TAU * k as f64 / 12.).sin_cos();
        lamp(m, lenses, deck + v(c, 0., s) * 6.79, GREEN);
    }
}

fn wind_cone(m: &mut Surface, lenses: &mut Surface, [x, y, z]: [f32; 3]) {
    let foot = v(x.into(), z.into(), -f64::from(y));
    m.cylinder(foot, foot + V::Y * 7.1, 0.075, 12, ALLOY);
    let wind = game_sim::mobpit::airfield::Wind::at(x, y, z + 6.5);
    let axis = v(wind.east.into(), -0.71, -f64::from(wind.north)).normalize();
    let first = m.uv.len();
    let at = foot + V::Y * 6.5;
    for k in 0..7 {
        let t = k as f64;
        m.lathe(
            at,
            axis,
            &[
                [t * 0.42, 0.49 - 0.044 * t],
                [(t + 1.) * 0.42, 0.446 - 0.044 * t],
            ],
            20,
            Paint(if k % 2 == 0 { 0xe95116 } else { 0xfff8d7 }, 32.),
        );
    }
    for (uv, st) in m.uv[first..]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(m.coords[first..].as_chunks::<2>().0)
    {
        uv[1] = st[0];
    }
    lights::halo(lenses, foot + V::Y * 7.21, BEACON);
    m.oval(foot + V::Y * 7.21, V::splat(0.106), 10, BEACON);
}

pub(super) fn lamp(m: &mut Surface, lenses: &mut Surface, a: V, paint: Paint) {
    // The light that falls onto the tarmac remains horizontal, even
    // when the billboard of the bulb turns to face the eye.
    let ground = a + V::Y * 0.024;
    let x = V::X * 1.23;
    let z = V::Z * 1.23;
    lenses.panel(
        [
            ground - x - z,
            ground - x + z,
            ground + x + z,
            ground + x - z,
        ],
        Paint(paint.0, 46.),
    );
    lights::halo(lenses, a + V::Y * 0.168, paint);
    m.cylinder(a, a + V::Y * 0.142, 0.083, 8, DARK);
    m.oval(a + V::Y * 0.168, v(0.083, 0.064, 0.083), 8, paint);
}

fn tower(m: &mut Surface, lenses: &mut Surface, base: V) {
    let y = V::Y;
    let panel = Paint(0xdddacc, 30.);
    m.block(base + y * 5.1, v(5.4, 10.2, 5.4), panel);
    for s in [-1., 1.] {
        m.block(base + v(2.7 * s, 5., 0.), v(0.21, 9.93, 1.2), INK);
        m.block(base + v(0., 5., 2.7 * s), v(1.24, 9.93, 0.23), STRIPE);
        for j in 0..5 {
            m.block(
                base + v(-1.52, 1.47 + j as f64 * 1.72, 2.7 * s),
                v(1.42, 0.74, 0.18),
                KEEL,
            );
        }
    }
    for (h, r, paint) in [
        (10.42, 4.34, INK),
        (10.76, 3.64, PAINT),
        (14., 4.19, INK),
        (14.31, 4.28, STRIPE),
        (14.62, 3.15, DARK),
    ] {
        m.cylinder(base + y * h, base + y * (h + 0.33), r, 12, paint);
    }
    m.lathe(
        base,
        y,
        &[[11., 3.398], [14., 3.88]],
        12,
        Paint(0x28424e, 33.),
    );
    for i in 0..12 {
        let (s, c) = (i as f64 * TAU / 12.).sin_cos();
        let axis = v(s, 0., c);
        m.pipe(
            base + y * 11. + axis * 3.40,
            base + y * 14. + axis * 3.89,
            0.075,
            DARK,
        );
        m.pipe(
            base + y * 10.69 + axis * 4.23,
            base + y * 11.72 + axis * 4.23,
            0.031,
            ALLOY,
        );
        let (s, c) = ((i + 1) as f64 * TAU / 12.).sin_cos();
        m.pipe(
            base + y * 11.72 + axis * 4.23,
            base + y * 11.72 + v(s, 0., c) * 4.23,
            0.037,
            ALLOY,
        );
    }
    m.oval(base + y * 15.8, V::splat(1.08), 24, PAINT);
    mast(m, lenses, base + v(1.92, 14.88, -1.4), 4.);
}

fn mast(m: &mut Surface, lenses: &mut Surface, at: V, height: f64) {
    lights::halo(lenses, at + V::Y * height, BEACON);
    for k in 0..8 {
        let a = k as f64 * height / 8.;
        let b = a + height / 8.;
        for i in 0..3 {
            let direction = |i| {
                let (s, c) = (i as f64 * TAU / 3.).sin_cos();
                v(c, 0., s)
            };
            let a0 = at + direction(i) * 0.53 + V::Y * a;
            let top = at + direction(i) * 0.53 + V::Y * b;
            let next = at + direction(i + 1) * 0.53 + V::Y * b;
            let paint = if k % 2 == 1 { RED } else { PAINT };
            m.pipe(a0, top, 0.07, paint);
            m.pipe(top, next, 0.042, paint);
            m.pipe(a0, next, 0.032, paint);
        }
    }
    m.oval(at + V::Y * height, V::splat(0.186), 10, BEACON);
}
