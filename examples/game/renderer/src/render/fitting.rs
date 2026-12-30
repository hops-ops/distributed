//! A private WebGPU stage. Reuse the validated Vesper models and the game's
//! animation path. The live camera, world, player state and peers are untouched.
use super::avatar::scatter::Scatter;
use super::{
    avatar, mesh_from, Arc, Color, Drawn, GpuApp, HtmlCanvasElement, JsValue, Light, Material,
    Mesh, MeshBasicMaterial, NodeKind, Object3D, PitRenderer, Quaternion, RendererConfig, Side,
    Vector3,
};
use crate::{pose, wardrobe::Outfit};
use distributed_game_three::{LightingConfig, Vec3};
use game_sim::{
    mobpit::living,
    vesper::{self, Kit},
};
use wasm_bindgen::prelude::wasm_bindgen;

fn js(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
pub struct FittingRoom {
    gpu: GpuApp,
    turntable: Object3D,
    rim: Object3D,
    cyclorama: Object3D,
    /// Not on software WebGPU.
    scatter: Option<Scatter>,
    lighting: u8,
    actors: [avatar::Avatar; 2],
    clocks: [pose::Motion; 2],
    reduced: bool,
    raised: f64,
    tracking: Vector3,
    attack_hold: f64,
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
        let config = RendererConfig {
            fov: 30.,
            samples: 4,
            srgb: false,
            near: 0.05,
            far: 30.,
            lighting: LightingConfig {
                sky: 0xb7d9ff,
                ground: 0xa98475,
                hemi_intensity: 1.40,
                sun_color: 0xffecd8,
                sun_intensity: 2.45,
                sun_position: Vec3::new(-3., 4., 4.),
                sun_target: Vec3::new(0., 0.8, 0.),
            },
            ..RendererConfig::default()
        };
        let mut gpu = GpuApp::mount(canvas, config).await.map_err(js)?;
        // The key is a softbox, not the sun. An edge of its shadow is never
        // narrower than a few texels (`seen` in sunlight.wgsl), so texels of
        // 2.4 mm make it about 7 mm wide, and a collar still meets its neck.
        let sun = gpu.sun_node();
        let key = gpu.scene_mut().get_mut(sun).map_err(js)?;
        key.cast_shadow = true;
        key.shadow.map_size = Some(1024);
        key.shadow.extent = 1.25;
        key.shadow.bias = -0.0002;
        key.shadow.normal_bias = 0.002;
        key.shadow.far = 14.;
        let stage = gpu
            .compile_output_shader(include_str!("fitting.wgsl"))
            .await
            .map_err(js)?;
        let scene = gpu.scene_mut();
        let rim = scene.insert(NodeKind::Light(Light::Directional {
            color: Color::from_hex(0xb0e1ff),
            intensity: 3.35,
            target: Vector3::Y,
        }));
        scene.get_mut(rim).map_err(js)?.position = Vector3::new(2.7, 3., -3.);
        // Skin: after the lights, before the programs that read it.
        let software = self.inner.borrow().arms.software;
        let scatter = if software {
            None
        } else {
            Some(Scatter::new(&mut gpu).await.map_err(js)?)
        };
        let mut programs = avatar::Programs::new(&gpu, true, None, scatter.as_ref())
            .await
            .map_err(js)?;
        if software {
            programs.standard();
        }
        let scene = gpu.scene_mut();
        let geometry = mesh_from(
            vec![
                -10., -0.021, 6., 10., -0.021, 6., 10., -0.021, -2., -10., -0.021, -2., -10.,
                -0.021, -2., 10., -0.021, -2., 10., 8., -2., -10., 8., -2.,
            ],
            vec![0.; 16],
            vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
        )
        .map_err(js)?;
        let mut paint = MeshBasicMaterial::default();
        paint.properties.side = Side::Double;
        paint.properties.vertex_program = Some(Arc::new(stage));
        let cyclorama = scene.insert(NodeKind::Mesh(Mesh::new(
            Arc::new(geometry),
            Arc::new(Material::Basic(paint)),
        )));
        let turntable = scene.insert(NodeKind::Group);
        let mut actor = |i| {
            models
                .spawn(scene, turntable, i, true, &programs)
                .map_err(js)
        };
        let actors = [actor(0)?, actor(1)?];
        Ok(FittingRoom {
            gpu,
            turntable,
            rim,
            cyclorama,
            scatter,
            lighting: 0,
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
    fn light(&mut self, preset: u8) -> Result<(), JsValue> {
        if preset == self.lighting {
            return Ok(());
        }
        let (key, fill, edge) = match preset {
            1 => (
                (0xffbc83, 3.52, Vector3::new(4., 1.7, 2.17)),
                (0x94bafd, 0xdf8664, 1.26),
                (0xff9955, 4.32, Vector3::new(-2.8, 2.6, -3.)),
            ),
            2 => (
                (0xb1cfff, 1.95, Vector3::new(-3.6, 3.6, 2.76)),
                (0x8aafff, 0x806882, 0.88),
                (0xff9d5a, 3.49, Vector3::new(3.4, 1.88, -2.1)),
            ),
            _ => (
                (0xffecd8, 2.45, Vector3::new(-3., 4., 4.)),
                (0xb7d9ff, 0xa98475, 1.40),
                (0xb0e1ff, 3.35, Vector3::new(2.7, 3., -3.)),
            ),
        };
        let sun = self.gpu.sun_node();
        let hemi = self.gpu.hemi_node();
        let scene = self.gpu.scene_mut();
        for (id, (hex, power, pos)) in [(sun, key), (self.rim, edge)] {
            let node = scene.get_mut(id).map_err(js)?;
            node.position = pos;
            if let NodeKind::Light(Light::Directional {
                color, intensity, ..
            }) = &mut node.kind
            {
                *color = Color::from_hex(hex);
                *intensity = power;
            }
        }
        if let NodeKind::Light(Light::Hemisphere {
            sky,
            ground,
            intensity,
            ..
        }) = &mut scene.get_mut(hemi).map_err(js)?.kind
        {
            *sky = Color::from_hex(fill.0);
            *ground = Color::from_hex(fill.1);
            *intensity = fill.2;
        }
        self.lighting = preset;
        Ok(())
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
    /// The same slots and actions as a live player. Previewing a locked item
    /// never causes a network command, and grants no movement or damage.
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
    ) -> Result<(), JsValue> {
        if !vesper::allowed(look, gear, u16::MAX) || !angle.is_finite() || !zoom.is_finite() {
            return Err(js("Invalid fitting"));
        }
        let dt = elapsed_ms.clamp(0., 66.);
        self.light(sky)?;
        let index = vesper::FRAME.read(look) as usize;
        let stage = Outfit {
            look,
            kit: Kit(gear),
            physique,
            stowed: false,
            close: true,
        };
        let hovering = action == 5 && stage.kit.flight();
        let swing = u8::from((1..=3).contains(&action));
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
        let (width, height) = self.gpu.size();
        let aspect = f64::from(width) / f64::from(height.max(1));
        let camera = self.gpu.camera_node();
        let scene = self.gpu.scene_mut();
        if let NodeKind::Camera(super::Camera::Perspective(lens)) =
            &mut scene.get_mut(camera).map_err(js)?.kind
        {
            lens.aspect = aspect;
        }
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
                },
                |_, _| Some(0.),
            )
            .map_err(js)?;
        let footwear = (-zoom).clamp(0., 1.);
        let zoom = zoom.clamp(0., 1.);
        let height = crate::wardrobe::STATURE[index] * stage.scale()[1];
        // Include the swept blade and a guard's outstretched elbow in
        // the turntable framing, even on a narrow tablet.
        let armed = stage.kit.has(vesper::SWORD);
        self.attack_hold = if swing > 0 {
            1750.
        } else {
            (self.attack_hold - dt).max(0.)
        };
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
        if let NodeKind::Mesh(mesh) = &mut scene.get_mut(self.cyclorama).map_err(js)?.kind {
            Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms[0] = [sky.into(), lift as f32, angle as f32, 0.];
        }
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
        scene.get_mut(camera).map_err(js)?.position = Vector3::new(
            offset.x,
            focus + offset.y + 0.20 - 0.16 * zoom + 0.14 * footwear,
            distance + offset.z.max(0.),
        );
        scene
            .look_at(camera, Vector3::new(offset.x, focus + offset.y, 0.))
            .map_err(js)?;
        if let Some(scatter) = &self.scatter {
            let skin = self.actors[index].skin(self.gpu.scene());
            scatter.draw(&mut self.gpu, &skin).map_err(js)?;
        }
        self.gpu
            .present_resized(super::CanvasOutput::Direct)
            .map_err(js)
    }
}
