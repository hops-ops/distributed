//! A private WebGPU stage. Reuse the validated Vesper models and the game's
//! animation path. The live camera, world, player state and peers are untouched.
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
    actors: [avatar::Avatar; 2],
    clocks: [pose::Motion; 2],
    reduced: bool,
    raised: f64,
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
        let programs = avatar::Programs::new(&gpu, false).await.map_err(js)?;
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
        scene.insert(NodeKind::Mesh(Mesh::new(
            Arc::new(geometry),
            Arc::new(Material::Basic(paint)),
        )));
        let turntable = scene.insert(NodeKind::Group);
        let mut actor = |i| {
            models
                .spawn(scene, turntable, i, false, &programs)
                .map_err(js)
        };
        let actors = [actor(0)?, actor(1)?];
        Ok(FittingRoom {
            gpu,
            turntable,
            actors,
            clocks: std::array::from_fn(|_| pose::Motion::new("fitting", 100.)),
            reduced,
            raised: 0.,
            attack_hold: 0.,
        })
    }
}

#[wasm_bindgen]
impl FittingRoom {
    /// The same slots and actions as a live player. Previewing a locked item
    /// never causes a network command, and grants no movement or damage.
    pub fn draw(
        &mut self,
        look: u32,
        gear: u16,
        angle: f64,
        zoom: f64,
        action: u8,
        elapsed_ms: f64,
    ) -> Result<(), JsValue> {
        if !vesper::allowed(look, gear, vesper::MAX_RANK) || !angle.is_finite() || !zoom.is_finite()
        {
            return Err(js("Invalid fitting"));
        }
        let dt = elapsed_ms.clamp(0., 66.);
        let index = vesper::FRAME.read(look) as usize;
        let stage = Outfit {
            look,
            kit: Kit(gear),
            stowed: false,
            close: true,
        };
        let hovering = action == 5 && stage.kit.flight();
        let swing = u8::from((1..=3).contains(&action));
        let entity = Drawn {
            face: -std::f32::consts::FRAC_PI_2,
            hp: 100.,
            mine: true,
            look: Some(look),
            gear: Some(gear),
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
                hp: 100.,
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
                    wind: Vector3::new(1.95, 0., -0.82),
                    dt: dt / 1000.,
                    reduced: self.reduced,
                },
                |_, _| Some(0.),
            )
            .map_err(js)?;
        let zoom = zoom.clamp(0., 1.);
        let height = [1.82, 1.70][index] * stage.scale()[1];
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
        let focus = height
            * (0.475
                + 0.442 * zoom
                + 0.077 * self.raised * (1. - zoom)
                + lift * (0.063 + 0.046 * zoom));
        let width = if armed { 0.93 } else { 0.45 };
        let full_body = (4.62 + 0.91 * self.raised) * (width / aspect.max(0.1)).max(1.);
        let portrait = if vesper::HAIR.read(look) == 5 {
            1.1
        } else {
            0.98
        };
        let distance = (full_body * (1. - zoom) + portrait * zoom) * height / 1.8;
        scene.get_mut(camera).map_err(js)?.position =
            Vector3::new(0., focus + 0.20 - 0.16 * zoom, distance);
        scene
            .look_at(camera, Vector3::new(0., focus, 0.))
            .map_err(js)?;
        self.gpu.present().map_err(js)
    }
}
