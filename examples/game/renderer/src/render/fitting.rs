//! A private WebGPU stage. Reuse the validated Vesper models and the game's
//! animation path. The live camera, world, player state and peers are untouched.
use super::avatar::scatter::Scatter;
use super::{
    avatar, mesh_from, Arc, BufferAccess, Color, Drawn, GpuApp, GpuBuffer, HtmlCanvasElement,
    JsValue, Light, Material, Matrix4, Mesh, NodeKind, Object3D, PitRenderer, Quaternion,
    RendererConfig, ShaderProgram, Vector3,
};
use crate::{face::Mood, pose, speech::Line, wardrobe::Outfit};
use distributed_game_three::three_rs_wasm::material::MeshStandardMaterial;
use game_sim::{
    mobpit::living,
    vesper::{self, Kit},
};
use wasm_bindgen::prelude::wasm_bindgen;

mod lens;
mod still;

fn js(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

/// A box of light: a lamp behind cloth, as large as `size` in metres. It hangs `at` so many
/// metres from the face, whoever stands there, and is turned to it. `power` is what it gives
/// there.
struct Softbox {
    color: u32,
    power: f64,
    at: Vector3,
    size: [f64; 2],
}

/// What hangs there and is so large is turned to the face: from its middle to its right and
/// to its upper edge.
fn halves(at: Vector3, size: [f64; 2]) -> [Vector3; 2] {
    let front = -at.normalize();
    let across = Vector3::Y.cross(front).normalize();
    [
        across * (size[0] / 2.),
        front.cross(across) * (size[1] / 2.),
    ]
}

struct Setup {
    key: Softbox,
    /// The key is a disc, which shows in the eyes. It lights like a square of its size.
    round: bool,
    rim: Softbox,
    /// What the room gives back from above, from below, and how much of it.
    fill: (u32, u32, f64),
}

/// A key hangs no more than 25 degrees above the eyes. Those mirror it in the upper half of
/// the iris. At 33 the lid of Kael hides that, and his eyes look dead.
const SETUPS: [Setup; 4] = [
    // A softbox of 90 x 120 cm beside the camera, a strip of 30 x 120 cm behind, white walls.
    Setup {
        key: Softbox {
            color: 0xfff1e4,
            power: 3.1,
            at: Vector3::new(-1.27, 0.93, 1.52),
            size: [0.9, 1.2],
        },
        round: false,
        rim: Softbox {
            color: 0xcfe6ff,
            power: 3.8,
            at: Vector3::new(1.55, 1.13, -1.75),
            size: [0.3, 1.2],
        },
        fill: (0xe2ebf6, 0xb8a698, 1.85),
    },
    // The last sun through a frame of silk of one square metre, and what it leaves behind.
    Setup {
        key: Softbox {
            color: 0xffbe85,
            power: 3.9,
            at: Vector3::new(2.55, 0.76, 1.9),
            size: [1., 1.],
        },
        round: false,
        rim: Softbox {
            color: 0xff9955,
            power: 4.,
            at: Vector3::new(-1.6, 0.88, -1.7),
            size: [0.4, 1.],
        },
        fill: (0xa9c0ea, 0xc08a6c, 1.45),
    },
    // A night: a cold lamp behind 160 cm of cloth, and a warm bulb in a window.
    Setup {
        key: Softbox {
            color: 0xb9d3ff,
            power: 3.,
            at: Vector3::new(-1.81, 1.18, 1.92),
            size: [1.6, 1.6],
        },
        round: false,
        rim: Softbox {
            color: 0xff9d5a,
            power: 4.4,
            at: Vector3::new(2., 0.5, -1.23),
            size: [0.3, 0.3],
        },
        fill: (0x8fb0f5, 0x706a86, 1.),
    },
    // The softbox closer by, in a dark room. One side of a face is lit and the other in the
    // shade, and little gets to the paper: it is more than twice as far from the lamp.
    Setup {
        key: Softbox {
            color: 0xfff1e4,
            power: 4.4,
            at: Vector3::new(-0.93, 0.68, 1.11),
            size: [1., 1.],
        },
        round: true,
        rim: Softbox {
            color: 0xe4efff,
            power: 2.3,
            at: Vector3::new(1.42, 0.97, -1.31),
            size: [0.3, 1.4],
        },
        fill: (0xe6edf5, 0xc4b4a6, 0.44),
    },
];

/// How long everything is left alone before the figure holds its breath for a picture, and
/// how long it takes to come to rest, in milliseconds.
const ALONE: f64 = 1200.;
const REST: f64 = 600.;

/// With a smaller budget of pixels than that, the figure moves without the depth of its fill
/// light: four of the six shadow maps, and most of what a pixel costs. It also has half of
/// the hair then. Both until it comes to rest: frames without all that are fast, and say
/// nothing about a frame with it.
const PLAIN: u32 = 1_100_000;

/// While the figure moves it has all of its hairs only where a pixel is so many metres wide.
/// With wider pixels it has fewer: they would only flicker. A still picture has them all.
const HAIR: f64 = 0.00022;

/// Focal lengths in millimetres, on film 24 mm high: for a whole figure, and for a face.
/// A face from close by has a large nose and no ears.
const WHOLE: f64 = 44.785;
const FACE: f64 = 85.;

/// All that a draw is asked for. The same again is one more frame of the same picture.
type Asked = ([u32; 6], [u64; 4], [u8; 3]);

#[wasm_bindgen]
pub struct FittingRoom {
    gpu: GpuApp,
    turntable: Object3D,
    rim: Object3D,
    sky: Vec<Object3D>,
    stage: GpuBuffer,
    /// How far the skin under each hair of a beard has moved.
    whiskers: GpuBuffer,
    /// Not on software WebGPU.
    scatter: Option<Scatter>,
    still: still::Still,
    software: bool,
    asked: Option<Asked>,
    /// A place on the pad of moods.
    mood: [f64; 2],
    /// What the figure is about to say.
    line: Option<Line>,
    alone: f64,
    /// How many pixels a frame may have while the figure moves.
    budget: u32,
    plain: bool,
    actors: [avatar::Avatar; 2],
    clocks: [pose::Motion; 2],
    reduced: bool,
    raised: f64,
    tracking: Vector3,
    attack_hold: f64,
}

/// A roll of paper, down a wall and out over the floor without an edge between them.
fn sweep() -> Result<super::BufferGeometry, String> {
    // Under the lowest sole, without a line where the two would meet.
    const FLOOR: f64 = -0.002;
    const BEND: f64 = 1.4;
    let bend = (0..=16).map(|i| {
        let (sin, cos) = (std::f64::consts::FRAC_PI_2 * f64::from(i) / 16.).sin_cos();
        [FLOOR + BEND * (1. - cos), -1.2 - BEND * sin]
    });
    let rows: Vec<_> = std::iter::once([FLOOR, 6.])
        .chain(bend)
        .chain([[9., -1.2 - BEND]])
        .collect();
    let positions: Vec<f32> = rows
        .iter()
        .flat_map(|&[y, z]| [-10., y, z, 10., y, z].map(|v| v as f32))
        .collect();
    let faces = (0..rows.len() as u32 - 1)
        .map(|i| 2 * i)
        .flat_map(|a| [a, a + 1, a + 3, a, a + 3, a + 2])
        .collect();
    mesh_from(positions, vec![0.; 4 * rows.len()], faces)
}

#[wasm_bindgen]
impl PitRenderer {
    #[wasm_bindgen(js_name = fittingRoom)]
    pub async fn fitting_room(
        &self,
        canvas: HtmlCanvasElement,
        reduced: bool,
    ) -> Result<FittingRoom, JsValue> {
        let models = self
            .inner
            .borrow()
            .avatars
            .clone()
            .ok_or_else(|| js("Characters are still loading"))?;
        let software = self.inner.borrow().arms.software;
        let config = RendererConfig {
            // The frames have the samples (still.rs), and the canvas gets the picture.
            samples: 1,
            srgb: false,
            near: 0.05,
            far: 30.,
            ..RendererConfig::default()
        };
        // Four samples of light for each of more pixels than that are a lot of memory.
        let mut gpu = GpuApp::mount_with_pixel_limit(canvas, config, Some(1 << 22))
            .await
            .map_err(js)?;
        let key = gpu.sun_node();
        let scene = gpu.scene_mut();
        let mut lamp = || {
            scene.insert(NodeKind::Light(Light::Directional {
                color: Color::BLACK,
                intensity: 0.,
                target: Vector3::ZERO,
            }))
        };
        let rim = lamp();
        // Each is one more shadow map, and what the fill light has of depth. The software
        // renderer draws the key's alone.
        let sky: Vec<_> = (0..if software { 0 } else { 4 }).map(|_| lamp()).collect();
        let maps = [key].into_iter().chain((!software).then_some(rim));
        for id in maps.chain(sky.iter().copied()) {
            let node = scene.get_mut(id).map_err(js)?;
            node.cast_shadow = true;
            node.shadow.map_size = Some(1024);
            node.shadow.far = 14.;
        }
        let stage = GpuBuffer::zeroed(gpu.renderer(), 112, BufferAccess::Uniform).map_err(js)?;
        let whiskers = 16 * crate::hair::beard::MOST as u64;
        let whiskers =
            GpuBuffer::zeroed(gpu.renderer(), whiskers, BufferAccess::Read).map_err(js)?;
        let around = include_str!("stage.wgsl");
        // Skin: after the lights, before the programs that read it.
        let scatter = if software {
            None
        } else {
            Some(
                Scatter::new(&mut gpu, around, &[&stage])
                    .await
                    .map_err(js)?,
            )
        };
        let mut programs = avatar::Programs::new(
            &gpu,
            true,
            false,
            around,
            &[&stage, &whiskers],
            scatter.as_ref(),
        )
        .await
        .map_err(js)?;
        if software {
            programs.standard();
        }
        let paper = ShaderProgram::with_surface(
            gpu.renderer(),
            include_str!("sunlight.wgsl"),
            around,
            include_str!("fitting.wgsl"),
            &[&stage],
            &[],
        )
        .await
        .map_err(js)?;
        let still = still::Still::new(&gpu).await.map_err(js)?;
        let scene = gpu.scene_mut();
        let mut material = MeshStandardMaterial::default();
        material.properties.color = Color::from_hex(0x6b6b6b);
        material.properties.vertex_program = Some(Arc::new(paper));
        scene.insert(NodeKind::Mesh(Mesh::new(
            Arc::new(sweep().map_err(js)?),
            Arc::new(Material::Standard(material)),
        )));
        let turntable = scene.insert(NodeKind::Group);
        let mut actor = |i| {
            let mut actor = models
                .spawn(scene, turntable, i, true, &programs)
                .map_err(js)?;
            if !software {
                actor.portrait();
            }
            Ok::<_, JsValue>(actor)
        };
        let actors = [actor(0)?, actor(1)?];
        Ok(FittingRoom {
            gpu,
            turntable,
            rim,
            sky,
            stage,
            whiskers,
            scatter,
            still,
            software,
            asked: None,
            mood: [0.; 2],
            line: None,
            alone: 0.,
            budget: u32::MAX,
            plain: false,
            actors,
            clocks: std::array::from_fn(|_| pose::Motion::new("fitting", 100.)),
            reduced,
            raised: 0.,
            tracking: Vector3::ZERO,
            attack_hold: 0.,
        })
    }
}

impl FittingRoom {
    /// Hang the lamps for one frame. While the figure moves each is a point with the soft
    /// shadow of its size; the frames of a still picture see another part of it each. The
    /// shadow maps cover `extent` metres around the `target` of the camera.
    fn light(
        &mut self,
        preset: u8,
        frame: u32,
        plain: bool,
        face: Vector3,
        target: Vector3,
        extent: f64,
    ) -> Result<(), JsValue> {
        let setup = SETUPS.get(usize::from(preset)).unwrap_or(&SETUPS[0]);
        let first = frame == 0;
        let point = lens::spread(frame);
        let hemi = self.gpu.hemi_node();
        let key = self.gpu.sun_node();
        let scene = self.gpu.scene_mut();
        let mut hang = |id, way: Vector3, wide: f64, hex, power| {
            let node = scene.get_mut(id).map_err(js)?;
            node.position = target + way;
            node.shadow.extent = extent;
            node.shadow.radius = wide;
            node.kind = NodeKind::Light(Light::Directional {
                color: Color::from_hex(hex),
                intensity: power,
                target,
            });
            Ok::<_, JsValue>(())
        };
        for (id, lamp) in [(key, &setup.key), (self.rim, &setup.rim)] {
            // More often through its middle, which is brighter. The rest of its width is
            // in the soft edge of every frame.
            let [x, y] = point.map(|v| (2. * v - 1.) * (2. * v - 1.).abs().powf(0.25) * 0.85);
            let [across, along] = halves(lamp.at, lamp.size);
            let way = lamp.at + across * x + along * y;
            let wide = (across.length() * along.length()).sqrt() / way.length();
            let wide = if first { wide } else { wide / 2. };
            hang(id, way, wide, lamp.color, lamp.power)?;
        }
        // One from above the camera and one from below it are best while there are but four.
        let turn = if first { [0.5, 0.25] } else { point };
        let wide = if first { 0.45 } else { 0.12 };
        for (&id, way) in self.sky.iter().zip(lens::dome::<4>(turn)) {
            hang(id, 4. * way, wide, 0, 0.)?;
        }
        for &id in &self.sky {
            scene.get_mut(id).map_err(js)?.cast_shadow = !plain;
        }
        let (sky, ground, intensity) = setup.fill;
        scene.get_mut(hemi).map_err(js)?.kind = NodeKind::Light(Light::Hemisphere {
            sky: Color::from_hex(sky),
            ground: Color::from_hex(ground),
            intensity,
        });
        let panels = [&setup.key, &setup.rim].map(|lamp| (lamp.at, lamp.size));
        // The taps of a shadow (sunlight.wgsl) turn in another order than the lamp moves in, or
        // the frames keep the stripes of one.
        let taps = lens::spread(5 * frame)[0];
        let mut rows = [[taps as f32, 0., 0., 0.]; 7];
        for (rows, (at, size)) in rows.as_chunks_mut::<3>().0.iter_mut().zip(panels) {
            let [across, along] = halves(at, size);
            for (row, v) in rows.iter_mut().zip([face + at, across, along]) {
                *row = v.extend(at.length_squared()).as_vec4().to_array();
            }
        }
        rows[1][3] = f32::from(setup.round);
        self.stage
            .write(self.gpu.renderer(), 0, bytemuck::cast_slice(&rows))
            .map_err(js)
    }
}

/// Studio samples never enter a gameplay command or the local save.
fn preview(demo: u8, condition: u32, wear: u32, equipped: Kit, selected: Kit) -> (u32, u32) {
    use vesper::condition::*;
    let mut body = Body::default();
    let mut items = Closet::default();
    match demo {
        1 => body.put(WATER, 15),
        2 => {
            body.put(0, 15);
            body.put(1, 8);
            body.put(SOIL, 8);
            body.put(SWEAT, 13);
            items.mark(selected, &[TOP, BOTTOM, HANDS, HARNESS, BRACERS], LEFT);
            items.mark(selected, &[COWL, BELT, HANDS], RIGHT);
            items.mark(selected, &[TOP, BOTTOM, SHOES], MUD);
        }
        3 => {
            body.put(SOOT, 14);
            body.put(SWEAT, 10);
            items.mark(
                selected,
                &[TOP, BOTTOM, SHOES, COWL, BELT, HARNESS, BRACERS],
                CHAR,
            );
        }
        4 => {}
        _ => return (condition, Closet::preview(wear, equipped, selected)),
    }
    (body.0, items.project(selected))
}

#[wasm_bindgen]
impl FittingRoom {
    /// What the device can keep up with while the figure moves (frame-pacing.ts). A picture
    /// of a figure at rest always has all of its pixels and all of its light.
    #[wasm_bindgen(js_name = setMovingPixels)]
    pub fn set_moving_pixels(&mut self, pixels: u32) {
        self.budget = pixels.max(1);
    }

    /// Which face to make: a place on a round pad with six moods around it, calm in the middle.
    pub fn feel(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.mood = [x, y];
        }
    }

    /// Read a line of text aloud, without a voice.
    pub fn say(&mut self, text: &str) {
        self.line = Some(Line::read(text));
    }

    /// The same slots and actions as a live player. Previewing a locked item
    /// never causes a network command, and grants no movement or damage.
    /// True while the figure moves.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        look: u32,
        gear: u32,
        angle: f64,
        zoom: f64,
        action: u8,
        elapsed_ms: f64,
        sky: u8,
        demo: u8,
        condition: u32,
        wear: u32,
        equipped: u32,
        physique: u32,
    ) -> Result<bool, JsValue> {
        if !vesper::allowed(look, gear, u16::MAX) || !angle.is_finite() || !zoom.is_finite() {
            return Err(js("Invalid fitting"));
        }
        let dt = elapsed_ms.clamp(0., 66.);
        let index = vesper::FRAME.read(look) as usize;
        let stage = Outfit {
            look,
            kit: Kit(gear),
            physique,
            stowed: false,
            close: true,
            fine: true,
        };
        let hovering = action == 5 && stage.kit.flight();
        let swing = u8::from((1..=3).contains(&action));
        self.attack_hold = if swing > 0 {
            1750.
        } else {
            (self.attack_hold - dt).max(0.)
        };
        let asked = (
            [look, gear, condition, wear, equipped, physique],
            [angle, zoom, self.mood[0], self.mood[1]].map(f64::to_bits),
            [action, sky, demo],
        );
        let face = &mut self.actors[index].face;
        if let Some(line) = self.line.take() {
            face.say(line);
        }
        for (mood, strength) in Mood::at(self.mood[0], self.mood[1]) {
            if strength > 0. {
                face.feel(mood, strength, 0.1);
            }
        }
        let settled = face.settled();
        let same = self.asked.replace(asked) == Some(asked)
            && self.attack_hold == 0.
            && settled
            && self.actors[index].settled();
        self.alone = if same { self.alone + dt } else { 0. };
        // Someone who breathes is never still. Left alone, they slow down and hold their
        // pose, not in a blink, and the frames from then on are one picture.
        let mut pace = if self.reduced {
            f64::from(u8::from(self.alone < REST / 2.))
        } else {
            (1. - (self.alone - ALONE) / REST).clamp(0., 1.)
        };
        if self.software {
            pace = 1.;
        } else if pace < 0.3 && self.actors[index].face.blink > 0.02 {
            pace = 0.3;
        }
        let dt = dt * pace;
        let (condition, wear) = preview(demo, condition, wear, Kit(equipped), stage.kit);
        let entity = Drawn {
            face: -std::f32::consts::FRAC_PI_2,
            hp: if demo == 2 && !self.reduced {
                82.
            } else {
                100.
            },
            condition,
            wear,
            mine: true,
            look: Some(look),
            gear: Some(gear),
            physique,
            combo: if swing > 0 { action } else { 0 },
            defense: u8::from(action == 4),
            swing,
            airborne: hovering,
            travel: if hovering {
                living::LIFT | living::FLYING
            } else {
                0
            },
            ..Default::default()
        };
        self.gpu.resize_to_canvas().map_err(js)?;
        let pixels = self.gpu.size();
        let aspect = f64::from(pixels.0) / f64::from(pixels.1.max(1));
        let camera = self.gpu.camera_node();
        let scene = self.gpu.scene_mut();
        for (i, actor) in self.actors.iter().enumerate() {
            scene.get_mut(actor.mount).map_err(js)?.visible = i == index;
        }
        scene.get_mut(self.turntable).map_err(js)?.quaternion = Quaternion::from_rotation_y(angle);
        let pose = self.clocks[index].sample(
            pose::Sample {
                room: [0; 2],
                local: [0.; 2],
                feet: 0.,
                height: 1.8,
                tier: 0,
                mob: false,
                swing,
                charge: 0.,
                airborne: hovering,
                dead: false,
                held: false,
                hp: entity.hp as f32,
                travel: entity.travel,
                water: -10.,
                rowing_speed: 0.,
                reduced_motion: self.reduced,
            },
            dt,
        );
        let viewer = scene.get(camera).map_err(js)?.position;
        let moving = pace > 0.;
        self.plain = moving && (self.plain || self.budget < PLAIN);
        self.actors[index]
            .update(
                scene,
                &pose,
                avatar::Tick {
                    entity: &entity,
                    distance: 0.,
                    camera_distance: 0.,
                    wind: Vector3::new(1.95, 0., -0.82) * if demo == 1 { 2.37 } else { 1. },
                    dt: dt / 1000.,
                    reduced: self.reduced,
                    solid: None,
                    contact: None,
                    // Someone who comes to rest looks up at whoever is there.
                    viewer: Some((viewer, 1. - pace)),
                },
                |_, _| Some(0.),
            )
            .map_err(js)?;
        let whiskers = self.actors[index].whiskers(scene).map_err(js)?;
        if !whiskers.is_empty() {
            self.whiskers
                .write(self.gpu.renderer(), 0, bytemuck::cast_slice(&whiskers))
                .map_err(js)?;
        }
        let scene = self.gpu.scene_mut();
        let footwear = (-zoom).clamp(0., 1.);
        let zoom = zoom.clamp(0., 1.);
        let height = crate::wardrobe::STATURE[index] * stage.scale()[1];
        // Include the swept blade and a guard's outstretched elbow in
        // the turntable framing, even on a narrow tablet.
        let armed = stage.kit.has(vesper::SWORD);
        let raised = f64::from(armed && (action == 4 || self.attack_hold > 0.));
        let ease = if self.reduced {
            1.
        } else {
            1. - (-dt * 0.019).exp()
        };
        self.raised += (raised - self.raised) * ease;
        // Track the blended lift, including the return to the floor. At
        // portrait distance the camera needs the full change in eye height.
        let lift = self.actors[index].flight;
        let focus = height
            * (0.475 - 0.39 * footwear
                + 0.442 * zoom
                + 0.077 * self.raised * (1. - zoom)
                + lift * (0.063 + 0.046 * zoom));
        let width = if armed { 0.93 } else { 0.45 };
        let full_body = (4.62 + 0.91 * self.raised) * (width / aspect.max(0.1)).max(1.);
        let portrait = match stage.kit.haircut(look) {
            7 | 14 => 1.19,
            5 | 8 | 9 | 11 | 12 | 15 => 1.10,
            _ => 0.98,
        };
        let boots = 1.09 * (1.04 / aspect.max(0.1)).max(1.);
        let distance = (full_body * (1. - zoom - footwear) + portrait * zoom + boots * footwear)
            * height
            / 1.8;
        // A strike or recoil can move the head well outside a portrait
        // crop. Follow sustained motion and leave small idle gestures alone.
        let head = self.actors[index].focus(scene).map_err(js)?;
        let center = Vector3::new(0., height * (0.917 + lift * 0.109), 0.);
        let target = (head - center).map(|v| v.signum() * (v.abs() - 0.018).max(0.));
        self.tracking = self.tracking.lerp(target, ease);
        let offset = self.tracking * zoom.powi(3);
        let target = Vector3::new(offset.x, focus + offset.y, 0.);
        // The longer the lens, the farther away it frames the same.
        let focal = WHOLE + (FACE - WHOLE) * zoom;
        let away = focal / WHOLE;
        let half = distance * (12. / WHOLE);
        if !self.software {
            let budget = if moving { self.budget } else { u32::MAX };
            let pixel = 2. * half / f64::from(lens::corner(pixels, budget)[1]);
            let some = if self.plain { 0.5 * HAIR } else { HAIR } / pixel;
            // More of them grow while the figure comes to rest: all in a face, and half of
            // them on a whole figure, where a pixel has ten hairs.
            let hairs = some.clamp(0.2, 1.).powf(pace) * (0.5 + 0.5 * zoom).powf(1. - pace);
            self.actors[index].thin(scene, hairs).map_err(js)?;
        }
        let from = target
            + Vector3::new(
                0.,
                (0.20 - 0.16 * zoom + 0.14 * footwear) * away,
                distance * away + offset.z.max(0.),
            );
        let Some(frame) = self.still.next(&self.gpu, !moving).map_err(js)? else {
            self.still.show(&mut self.gpu, self.software).map_err(js)?;
            return Ok(moving);
        };
        // The eye that is closer to the camera is in focus, and of someone who turned away
        // the back of the head. Of a whole figure, the front of it.
        let actor = &self.actors[index];
        let ahead = (target - from).normalize();
        let depth = |p: Vector3| (p - from).dot(ahead);
        let [a, b] = actor.eyes(self.gpu.scene()).map_err(js)?.map(depth);
        let sharp = if zoom == 0. {
            depth(target) - 0.1
        } else if a.min(b) < depth(head) {
            a.min(b)
        } else {
            depth(head) - 0.1
        };
        // At f/5.6 the hair behind a face is still hair. What moves is sharp all over.
        let opening = focal / 1000. / 5.6 / 2. * f64::from(u8::from(frame > 0));
        // Other orders of the same points, or a side of the lens would go with a side of
        // the pixel and of the lamp.
        let [x, y] = lens::spread(frame * 27 % 64);
        let beside = lens::on_disc(lens::spread(frame * 11 % 64)).map(|v| v * opening);
        let scene = self.gpu.scene_mut();
        let node = scene.get_mut(camera).map_err(js)?;
        node.position = from;
        if let NodeKind::Camera(super::Camera::Perspective(lens)) = &mut node.kind {
            lens.aspect = aspect;
            lens.fov = 2. * (12. / focal).atan().to_degrees();
            lens.projection_override = None;
            let mut projection = lens.projection_matrix().map_err(js)?;
            projection.z_axis.x += (2. * x - 1.) / f64::from(pixels.0);
            projection.z_axis.y += (2. * y - 1.) / f64::from(pixels.1);
            lens::shift(&mut projection, beside, sharp);
            lens.projection_override = Some(projection);
        }
        scene.look_at(camera, target).map_err(js)?;
        let face = Vector3::new(0., center.y, 0.);
        self.light(sky, frame, self.plain, face, target, (1.5 * half).min(1.25))?;
        if let Some(scatter) = &self.scatter {
            let skin = self.actors[index].skin(self.gpu.scene());
            scatter.draw(&mut self.gpu, &skin).map_err(js)?;
        }
        let budget = if moving { self.budget } else { u32::MAX };
        self.still.take(&mut self.gpu, budget).map_err(js)?;
        self.still.show(&mut self.gpu, self.software).map_err(js)?;
        Ok(moving)
    }
}
