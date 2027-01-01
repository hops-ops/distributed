//! Procedural aircraft. The loft, control surfaces, cabin and moving parts
//! share a local frame, including the rig and the pilot's eyepoint.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3 as V;
use game_sim::mobpit::airfield::Kind;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as V;
use mesh::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

mod apron;
pub mod attitude;
pub mod boarding;
mod cabin;
mod fuselage;
pub mod gear;
mod helicopter;
mod lights;
pub mod mesh;
mod plane;
pub mod scenery;
pub mod vortex;
pub mod wiper;

pub(crate) fn ramp(a: f64, b: f64, t: f64) -> f64 {
    let u = ((t - a) / (b - a)).clamp(0., 1.);
    u * u * (3. - 2. * u)
}

fn v(x: f64, y: f64, z: f64) -> V {
    V::new(x, y, z)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Hull,
    Glass,
    Door,
    DoorGlass,
    Rotor,
    TailRotor,
    RotorHead,
    Disc,
    TailDisc,
    MainGear,
    MainLegs,
    NoseFork,
    NoseWheel,
    Flaps,
    PortAileron,
    StarboardAileron,
    Elevator,
    Rudder,
    Stick,
    Collective,
    Starter,
    Interior,
}

#[derive(Default)]
pub struct Airframe {
    pub sections: Vec<(Part, Surface)>,
}

impl Airframe {
    fn add(&mut self, part: Part, surface: Surface) {
        if !surface.indices.is_empty() {
            self.sections.push((part, surface));
        }
    }
    pub fn build(kind: Kind) -> Self {
        let mut frame = Self::default();
        let mut hull = Surface::default();
        let mut glass = Surface::default();
        fuselage::skin(kind, &mut frame, &mut hull, &mut glass);
        match kind {
            Kind::Helicopter => helicopter::build(&mut frame, &mut hull, &mut glass),
            Kind::Plane => plane::build(&mut frame, &mut hull, &mut glass),
        }
        cabin::fit(kind, &mut frame);
        frame.add(Part::Hull, hull);
        frame.add(Part::Glass, glass);
        frame
    }
}

/// In aircraft coordinates. The model is posed about its seat, not its feet.
pub fn seat(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(0.55, 1.01, 0.395),
        Kind::Plane => v(0.13, 1.04, 0.292),
    }
}
pub fn eye(kind: Kind) -> V {
    seat(kind)
        + v(
            0.055,
            if kind == Kind::Helicopter {
                0.704
            } else {
                0.759
            },
            -0.019,
        )
}
pub fn hinge(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(1.24, 1.36, 0.97),
        Kind::Plane => v(0.85, 1.38, 0.672),
    }
}

pub fn pivot(kind: Kind, part: Part) -> V {
    match (kind, part) {
        (_, Part::Door | Part::DoorGlass) => hinge(kind),
        (Kind::Helicopter, Part::Rotor | Part::Disc | Part::RotorHead) => {
            let [x, h, _] = game_sim::mobpit::airfield::HUB;
            v(x.into(), h.into(), 0.)
        }
        (Kind::Helicopter, Part::TailRotor | Part::TailDisc) => v(-6.47, 1.94, 0.26),
        (Kind::Plane, Part::Rotor | Part::Disc) => v(2.49, 1.33, 0.),
        (_, Part::Elevator) => v(-4.31, 1.42, 0.),
        (_, Part::Rudder) => v(-4.53, 1.42, 0.),
        (_, Part::MainGear) => v(gear::MAIN[0], gear::MAIN[1], 0.),
        (_, Part::MainLegs) => v(0., gear::MOUNT, 0.),
        (_, Part::NoseWheel | Part::NoseFork) => v(gear::NOSE[0], gear::NOSE[1], 0.),
        (_, Part::Flaps) => v(-0.55, 2.255, 0.),
        (_, Part::PortAileron | Part::StarboardAileron) => v(-0.55, 2.285, 0.),
        (Kind::Helicopter, Part::Collective) => seat(kind) + v(-0.16, -0.204, -0.305),
        (_, Part::Starter) => cabin::starter(kind),
        (_, Part::Stick) => seat(kind) + v(0.41, -0.35, 0.),
        _ => V::ZERO,
    }
}

/// Collective handle in the rest position. One pivot for the moving part
/// and the pilot's hand keeps the handle in the palm through the full throw.
pub fn collective() -> V {
    seat(Kind::Helicopter) + v(0.205, 0.026, -0.305)
}

pub fn lever_angle(power: u8) -> f64 {
    -0.125 + 0.44 * f64::from(power) / f64::from(game_sim::mobpit::airfield::FULL)
}

/// Limit the visible advance when a batch of delayed room snapshots crosses
/// the moment the pilot steps aboard. Ordinary 30 Hz updates track the room
/// directly. Even a long frame cannot skip the open door and climb.
pub fn entry_progress(old: f64, target: f64, ms: f64) -> f64 {
    target.clamp(old, old + ms.clamp(0., 118.) * 0.00079)
}

/// Cover a discontinuous rescue between the last view of the wreck
/// and the first settled view of the apron. Never run on a door exit.
#[derive(Default)]
pub struct Rescue {
    wreck: bool,
    cover: f64,
}

impl Rescue {
    pub fn snap(&self) -> bool {
        self.wreck || self.cover > 0.
    }

    pub fn update(&mut self, wreck_tick: Option<u8>, dt: f64) -> f64 {
        use game_sim::mobpit::airfield::RESCUE;
        let step = dt / 0.38;
        if let Some(tick) = wreck_tick {
            // Hold until the room has confirmed the player's return.
            // Ticks can pause or go backwards on reconciliation.
            let left = f64::from(RESCUE.saturating_sub(tick));
            let target = ((18. - left) / 12.).clamp(0., 1.);
            self.cover = target.clamp(self.cover, self.cover + step);
        } else if self.wreck {
            self.cover = 1.16;
        } else {
            self.cover = (self.cover - step).max(0.);
        }
        self.wreck = wreck_tick.is_some();
        ramp(0., 1., self.cover)
    }
}

/// Thin airfoil with distinct rounded leading edge and trailing edge.
/// Sections run from the root to the tip, expressed as span, leading
/// edge, chord, dihedral and twist.
fn foil(
    mesh: &mut Surface,
    origin: V,
    along: V,
    across: V,
    sections: &[[f64; 5]],
    thickness: f64,
    paint: Paint,
) {
    let up = across.cross(along).normalize();
    let profile = |[reach, front, chord, rise, twist]: [f64; 5], t: f64| {
        let w = 0.5 * (1. - t.cos());
        let y = 5.
            * thickness
            * (0.2969 * w.sqrt() - 0.126 * w - 0.3516 * w * w + 0.2843 * w * w * w
                - 0.1015 * w.powi(4))
            * t.sin().signum();
        let h = rise + chord * (y + 0.065 * w * (1. - w) + twist * (0.3 - w));
        origin + across * reach + along * (front - chord * w) + up * h
    };
    let n = 32;
    for seg in sections.windows(2) {
        let start = mesh.points.len() as u32 / 3;
        for row in 0..2 {
            for i in 0..=n {
                let t = TAU * i as f64 / n as f64;
                let a = profile(seg[row], t);
                let tangent = profile(seg[row], t + 0.001) - profile(seg[row], t - 0.001);
                let span = profile(seg[1], t) - profile(seg[0], t);
                let normal = tangent.cross(span);
                mesh.point(a, normal, paint, [t as f32, seg[row][0] as f32]);
            }
        }
        for i in 0..n {
            let a = start + i;
            mesh.join([a, a + 1, a + n + 2, a + n + 1], false);
        }
    }
    for section in [sections[0], sections[sections.len() - 1]] {
        for i in 0..n / 2 {
            let k = TAU / n as f64;
            let a = k * (i as f64 + 0.001);
            let b = k * ((i + 1) as f64 - 0.001);
            mesh.panel([a, b, -b, -a].map(|t| profile(section, t)), paint);
        }
    }
}

pub const TREE_MATERIAL: &str = concat!(
    include_str!("render/flight/grid.wgsl"),
    include_str!("render/flight/chart.wgsl"),
    include_str!("render/flight/forest.wgsl")
);

pub const GRASS_MATERIAL: &str = concat!(
    include_str!("render/flight/grid.wgsl"),
    include_str!("render/flight/chart.wgsl"),
    include_str!("render/flight/lighting.wgsl"),
    include_str!("render/flight/grass.wgsl")
);

pub const LAND_MATERIAL: &str = concat!(
    include_str!("render/flight/grid.wgsl"),
    include_str!("render/flight/chart.wgsl"),
    include_str!("render/water/spectrum.wgsl"),
    include_str!("render/flight/lighting.wgsl"),
    include_str!("render/flight/coast.wgsl")
);

pub const TERMINAL_MATERIAL: &str = concat!(
    include_str!("render/flight/grid.wgsl"),
    include_str!("render/flight/chart.wgsl"),
    include_str!("render/flight/lighting.wgsl"),
    include_str!("render/flight/metal.wgsl"),
    include_str!("render/flight/terminal.wgsl")
);

pub const GLASS_MATERIAL: &str = concat!(
    include_str!("render/flight/grid.wgsl"),
    include_str!("render/flight/chart.wgsl"),
    include_str!("render/flight/lighting.wgsl"),
    include_str!("render/flight/metal.wgsl"),
    include_str!("render/flight/finish.wgsl"),
    include_str!("render/flight/flex.wgsl"),
    include_str!("render/flight/glazing.wgsl"),
    include_str!("render/flight/motion.wgsl"),
    include_str!("render/flight/optics.wgsl")
);

pub const AIRCRAFT_MATERIAL: &str = concat!(
    include_str!("render/flight/grid.wgsl"),
    include_str!("render/flight/chart.wgsl"),
    include_str!("render/flight/instruments.wgsl"),
    include_str!("render/flight/lighting.wgsl"),
    include_str!("render/flight/finish.wgsl"),
    include_str!("render/flight/flex.wgsl"),
    include_str!("render/flight/glazing.wgsl"),
    include_str!("render/flight/motion.wgsl"),
    include_str!("render/flight/metal.wgsl"),
    include_str!("render/flight/paint.wgsl")
);

#[cfg(any(target_arch = "wasm32", test))]
pub const AIRCRAFT_MOTION: &str = concat!(
    include_str!("render/flight/flex.wgsl"),
    include_str!("render/flight/temporal.wgsl")
);

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    #[test]
    fn rescue_covers_the_cut_without_easing_the_camera_across_the_map() {
        use game_sim::mobpit::airfield::RESCUE;
        for rate in [30, 60, 120] {
            let mut transition = Rescue::default();
            let dt = 1. / f64::from(rate);
            assert_eq!(transition.update(None, dt), 0.);
            assert!(!transition.snap());
            let mut opacity = 0.;
            for tick in 0..RESCUE {
                for _ in 0..rate / 30 {
                    let next = transition.update(Some(tick), dt);
                    assert!(next >= opacity);
                    if tick < RESCUE - 18 {
                        assert_eq!(next, 0.);
                    }
                    opacity = next;
                }
            }
            assert_eq!(opacity, 1.);
            assert_eq!(transition.update(Some(RESCUE - 23), dt), 1.);
            assert!(transition.snap());
            assert_eq!(transition.update(None, dt), 1.);
            for _ in 0..rate / 2 {
                let next = transition.update(None, dt);
                assert!(next <= opacity);
                opacity = next;
            }
            assert_eq!(opacity, 0.);
            assert!(!transition.snap());
        }
    }

    #[test]
    fn flight_kernels_and_aircraft_material_compile() {
        // Native tests have no WebGPU device. Supply only the small portion of
        // the Three material interface used by the actual draw shader.
        let material = |body: &str, cloud: usize| {
            let volume =
                format!("@group(1) @binding({cloud}) var<storage,read> cloudCells:array<u32>;");
            [
            r#"struct Draw { model:mat4x4<f32>,view:mat4x4<f32>,camera:vec4<f32>,
                    custom:array<vec4<f32>,8>, shadow_params:array<vec4<f32>,8> }
                struct VertexOut { position:vec3<f32>,local_position:vec3<f32>,
                    normal:vec3<f32>,local_normal:vec3<f32>,color:vec4<f32>,
                    uv:vec2<f32>,uv1:vec2<f32>,clip:vec4<f32>,instance_index:u32 }
var<private> vertex_instance_index:u32;
                var<private> u:Draw;
                fn light_count()->u32{return 0u;}
                fn shadow_visibility(i:u32,p:vec3<f32>,n:vec3<f32>)->f32{return 1.;}
                "#,
&volume,
            include_str!("render/flight/weather.wgsl"),
            include_str!("render/flight/clouds.wgsl"),
            body,
            "@fragment fn fs()->@location(0) vec4<f32>{var v:VertexOut;return shade(v,vec4(1.));}",
        ]
        .join("\n")
        };
        let canopy = concat!(
            include_str!("render/flight/grid.wgsl"),
            include_str!("render/flight/chart.wgsl"),
            include_str!("render/flight/canopy.wgsl")
        )
        .replace("@group(1)", "@group(0)");
        // The shutter samples original MSAA depth or the single-sample
        // depth of a native or upscaled temporal scene.
        let shutter = include_str!("render/flight/shutter.wgsl");
        let temporal = shutter.replace("texture_depth_multisampled_2d", "texture_depth_2d");
        assert_ne!(shutter, temporal);
        // Use the actual bindings of the shared motion pass. The same
        // blade table is an array of vec4s in paint and u32s in motion.
        let motion = [
            include_str!("../../../../distributed_game_three/src/gpu/temporal.wgsl"),
            include_str!("../../../../distributed_game_three/src/gpu/temporal/objects.wgsl"),
            AIRCRAFT_MOTION,
        ]
        .join("\n");
        for source in [
            shutter,
            &temporal,
            &motion,
            include_str!("render/flight/sheet.wgsl"),
            include_str!("render/flight/vapor.wgsl"),
            include_str!("render/flight/scatter.wgsl"),
            concat!(
                include_str!("render/flight/grid.wgsl"),
                include_str!("render/flight/horizon.wgsl")
            ),
            &canopy,
            &material(AIRCRAFT_MATERIAL, 4),
            &material(TERMINAL_MATERIAL, 2),
            &material(GLASS_MATERIAL, 4),
            &material(GRASS_MATERIAL, 2),
            &material(LAND_MATERIAL, 5),
            &material(TREE_MATERIAL, 3),
            &material(include_str!("render/flight/sky.wgsl"), 1),
            &material(include_str!("render/flight/guides.wgsl"), 1),
            &material(include_str!("render/flight/wash.wgsl"), 1),
            &material(include_str!("render/flight/rain.wgsl"), 1),
        ] {
            let module = naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        }
    }

    fn validate(m: &Surface) {
        assert!(m.points.iter().all(|v| v.is_finite()));
        assert!(m.normals.iter().all(|v| v.is_finite()));
        assert_eq!(m.points.len(), m.normals.len());
        assert_eq!(m.points.len(), m.colors.len());
        assert_eq!(m.uv.len() * 3, m.points.len() * 2);
        assert_eq!(m.coords.len(), m.uv.len());
        assert_eq!(m.indices.len() % 3, 0);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.points.len() / 3));
    }

    #[test]
    fn aircraft_have_fitted_cabins_openable_doors_and_separate_rotating_parts() {
        for kind in [Kind::Helicopter, Kind::Plane] {
            let frame = Airframe::build(kind);
            let mut triangles = 0;
            for (part, surface) in &frame.sections {
                validate(surface);
                // Interpolating between material ids can turn a panel
                // edge into a lens or an unrelated cockpit instrument.
                for &[a, b, c] in surface.indices.as_chunks::<3>().0 {
                    let paint = |i: u32| surface.uv[2 * i as usize];
                    assert!(
                        paint(a) == paint(b) && paint(a) == paint(c),
                        "{kind:?} mixes finishes"
                    );
                }
                // Aircraft::save_motion updates only these opaque paint
                // sections. Catch new moving vertices assigned elsewhere.
                if !matches!(
                    part,
                    Part::Glass | Part::DoorGlass | Part::Disc | Part::TailDisc
                ) {
                    for (p, uv) in surface
                        .points
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .zip(surface.uv.as_chunks::<2>().0)
                    {
                        if kind == Kind::Helicopter && uv[1] > 0. {
                            assert_eq!(*part, Part::Hull);
                            assert!(uv[1].fract() == 0. && (1.0..=25.).contains(&uv[1]));
                        }
                        if kind == Kind::Plane && p[2].abs() > 2.1 && p[1] > 2.02 {
                            assert!(
                                matches!(
                                    part,
                                    Part::Hull
                                        | Part::Flaps
                                        | Part::PortAileron
                                        | Part::StarboardAileron
                                ),
                                "{part:?}"
                            );
                        }
                    }
                }
                triangles += surface.indices.len() / 3;
            }
            assert!((7500..150000).contains(&triangles), "{kind:?} {triangles}");
            for id in [
                Part::Door,
                Part::DoorGlass,
                Part::Interior,
                Part::Starter,
                Part::Glass,
                Part::Hull,
                Part::Rotor,
                Part::Disc,
            ] {
                assert!(frame.sections.iter().any(|(node, _)| *node == id));
            }
            assert!(eye(kind).y > seat(kind).y);
            let parts: &[Part] = match kind {
                Kind::Plane => &[
                    Part::NoseWheel,
                    Part::MainGear,
                    Part::MainLegs,
                    Part::NoseFork,
                    Part::Flaps,
                    Part::PortAileron,
                    Part::StarboardAileron,
                ],
                Kind::Helicopter => &[Part::Collective, Part::TailDisc, Part::RotorHead],
            };
            for &part in parts {
                assert!(
                    frame.sections.iter().any(|(node, _)| *node == part),
                    "{part:?}"
                );
            }
        }
    }

    #[test]
    fn a_late_seat_report_still_animates_every_stage_of_entry() {
        let mut t = entry_progress(0., 1., 2800.);
        assert!(t < 0.115);
        let mut at_step = false;
        let mut on_skid = false;
        for _ in 0..50 {
            t = entry_progress(t, 1., 33.);
            at_step |= (0.23..0.33).contains(&t);
            on_skid |= (0.44..0.59).contains(&t);
        }
        assert!(at_step && on_skid && t == 1.);
        assert_eq!(entry_progress(0.44, 0.35, 16.), 0.44);
    }

    #[test]
    fn lifting_collective_keeps_the_grip_in_the_cabin() {
        let pivot = pivot(Kind::Helicopter, Part::Collective);
        let lever = collective() - pivot;
        let mut last = pivot.y;
        for power in 0..=game_sim::mobpit::airfield::FULL {
            let (s, c) = lever_angle(power).sin_cos();
            let y = pivot.y + c * lever.y + s * lever.x;
            assert!(y > last && y < eye(Kind::Helicopter).y - 0.4);
            last = y;
        }
    }

    #[test]
    fn island_mesh_and_airport_fit_the_gpu_batches() {
        let tile = scenery::patch();
        validate(&tile);
        assert_eq!(tile.points.len() / 3, 81);
        assert_eq!(tile.indices.len(), 8 * 8 * 6);
        validate(&scenery::water());
        validate(&scenery::tuft());
        let airport = scenery::airport();
        validate(&airport.terminal);
        let approach = airport.lenses;
        for [_, y, _, span] in airport.floods {
            assert!(y > 3. && span.abs() > 4.);
        }
        let city = scenery::coppercross(game_sim::mobpit::DEFAULT_SEED);
        validate(&city);
        assert!(city.uv.as_chunks::<2>().0.iter().any(|uv| uv[0] == 29.));
        validate(&approach);
        // Four slope lights and nine inset threshold lights on each end.
        let count = |tag: f32| {
            approach
                .uv
                .as_chunks::<2>()
                .0
                .iter()
                .filter(|v| v[0] == tag)
                .count()
                / 4
        };
        assert_eq!(count(4.), 10 * 9);
        assert_eq!(count(0.) + count(1.) + count(2.) + count(3.), 10 * 4);
        assert_eq!(count(41.), 5 * 12, "all five pads have a perimeter");
        assert_eq!(count(44.), 2 * scenery::FLOOD_PAIRS);
        validate(&scenery::fir());
    }

    #[test]
    fn dry_tiles_cover_the_entire_collision_forest_without_duplicates() {
        use game_sim::mobpit::airfield::islands::*;
        let mut data = scenery::survey(DEFAULT_SEED);
        assert_eq!(data.posts.len(), scenery::CHART_SAMPLES);
        assert!((1..scenery::PATCHES).contains(&data.patches.len()));
        for (&patch, bounds) in data.patches.iter().zip(data.patch_bounds()) {
            let (x, y) = ((patch & 65535) as usize, (patch >> 16) as usize);
            for row in y..=y + 8 {
                for col in x..=x + 8 {
                    let position = [
                        easting(col as i32 - WEST),
                        data.posts[row * scenery::WIDTH + col],
                        -axis(row as i32 - COAST),
                    ];
                    for (k, v) in position.into_iter().enumerate() {
                        assert!((bounds.min[k]..=bounds.max[k]).contains(&f64::from(v)));
                    }
                }
            }
        }
        for (tree, bounds) in data.trees.iter().zip(data.tree_bounds()) {
            let [x, y, z, h] = tree.map(f64::from);
            for (k, p) in [(0, x), (2, z)] {
                let spread = (0.247 * 1.654 + 0.056) * h;
                assert!(p - spread > bounds.min[k] && p + spread < bounds.max[k]);
            }
            assert!(y - 0.022 * h > bounds.min[1] && y + h < bounds.max[1]);
        }
        let mut pages = std::collections::HashSet::new();
        for &[x, _, z, _] in &data.trees {
            for dx in [-5, 26] {
                for dz in [-19, 4] {
                    pages.insert((
                        ((x / 1.375).floor() as i32 + dx) >> 7,
                        ((z / 1.375).floor() as i32 + dz) >> 7,
                    ));
                }
            }
        }
        let roofs = scenery::structures(DEFAULT_SEED);
        assert!(roofs.len() > HANGARS.len() + STRUCTURES.len());
        assert!(data.trees.len() + roofs.len() * 2 <= scenery::TREE_LIMIT);
        // The compute pass can reserve a page for each corner because
        // no projected footprint spans an entire 176 m page.
        for [[x, _, z, h], [w, d, _, _]] in roofs {
            let a = [
                ((x - w - 3.) / 1.375).floor() as i32,
                ((z - d - 3. - 39. * h / 38.) / 1.375).floor() as i32,
            ];
            let b = [
                ((x + w + 3. + 56. * h / 38.) / 1.375).ceil() as i32,
                ((z + d + 3.) / 1.375).ceil() as i32,
            ];
            assert!(b[0] - a[0] < 128 && b[1] - a[1] < 128);
            for i in [a[0], b[0]] {
                for j in [a[1], b[1]] {
                    pages.insert((i >> 7, j >> 7));
                }
            }
        }
        assert!(pages.len() <= scenery::SHADOW_PAGES);
        assert!((1200..scenery::TREE_LIMIT).contains(&data.trees.len()));
        for x in [0., -4350., -8334., -12700., -16320.] {
            let range = data.groves.visible(x);
            assert!(range.len() < data.trees.len());
            for (index, tree) in data.trees.iter().enumerate() {
                if (x - tree[0]).abs() < 4600. {
                    assert!(range.contains(&(index as u32)));
                }
            }
        }
        let mut all = Vec::new();
        for i in -WEST_GROVE..GROVE_RADIUS {
            for j in -GROVE_RADIUS..GROVE_RADIUS {
                if let Some([x, y, h, r]) = pine(DEFAULT_SEED, i, j) {
                    all.push([x, h, -y, r]);
                }
            }
        }
        let order = |tree: &[f32; 4]| tree.map(f32::to_bits);
        all.sort_unstable_by_key(order);
        data.trees.sort_unstable_by_key(order);
        assert_eq!(all.len(), data.trees.len());
        for (expected, actual) in all.into_iter().zip(data.trees) {
            assert_eq!(expected, actual);
        }
    }
}
