//! Vesper players share imported geometry and textures. Bind a fresh hierarchy
//! and mixer for each player, then sample it from distance travelled.
use super::{Arc, Color, NodeKind, Object3D, Quaternion, ShaderProgram};
use crate::face::Reaction;
use crate::raptor::talons::Perch;
use crate::speech::Line;
use crate::wardrobe::Outfit;
use distributed_game_three::three_rs_wasm::{
    geometry::DrawRange,
    gltf::{import_animated, AnimatedGltf},
    material::{Material, MeshBasicMaterial, MeshStandardMaterial, Texture},
    scene::Scene,
    shadow::ShadowProgram,
};
use game_sim::{
    mobpit::living,
    vesper::{self, Kit, SWORD},
};
use std::{
    f64::consts::{FRAC_PI_2, TAU},
    rc::Rc,
};
mod bundle;
mod comb;
mod compact;
mod dynamics;
mod ears;
mod features;
mod keys;
mod package;
mod patterns;
mod playback;
pub(super) mod portrait;
pub(super) mod scatter;
mod street;
mod template;
mod trail;
mod travel;

use features::Features;
use portrait::{Portraits, View};
use template::{Template, Wardrobe};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shading {
    Full,
    Standard,
    Albedo,
}

#[derive(Clone)]
pub(super) struct Programs {
    pub(super) color: Arc<ShaderProgram>,
    shadow: Option<Arc<ShadowProgram>>,
    white: Arc<Texture>,
    flat: Arc<Texture>,
    shading: Shading,
    /// Whether the renderer has to mix in the haze.
    fog: bool,
    /// For figures with hairs.
    portrait: bool,
}

impl Programs {
    /// Keep surface detail, the studio lighting and the outdoor shadow
    /// pass on software WebGPU, with a single set of texture bindings.
    pub(super) fn standard(&mut self) {
        self.shading = Shading::Standard;
    }

    /// On software adapters use albedo and room light for gameplay.
    pub(super) fn compact(&mut self, gpu: &mut super::GpuApp, training: bool) {
        if self.shading == Shading::Albedo {
            return;
        }
        self.shading = Shading::Albedo;
        let source = [
            if training {
                "const FATHOM = true;"
            } else {
                "const FATHOM = false;"
            },
            include_str!("avatar/deform.wgsl"),
            include_str!("avatar/gameplay.wgsl"),
            include_str!("avatar/compact.wgsl"),
        ]
        .join("\n");
        let compact = Arc::new(ShaderProgram::with_projection_unvalidated(
            gpu.renderer(),
            &source,
            &[],
            "fn project_vertex(s:VertexOut, p:vec3f)->VertexOut{return s;}",
        ));
        gpu.reuse_motion_shader(&self.color, &compact);
        self.color = compact;
    }

    /// The untextured, double-sided parts in the Vesper wardrobe,
    /// including cuffs, carried items and the skin visible in open shoes.
    pub(super) fn accessory(&self) -> Arc<Material> {
        let mut material = MeshStandardMaterial::default();
        material.properties.vertex_colors = true;
        material.properties.side = super::Side::Double;
        let mut material = Material::Standard(material);
        self.dress(&mut material);
        Arc::new(material)
    }

    /// Each vertex layout is one more shader to translate too. So whatever the plainer
    /// shadings draw has the one of the players. A GPU keeps the smaller meshes.
    pub(super) fn layout(
        &self,
        geometry: super::BufferGeometry,
    ) -> Result<super::BufferGeometry, String> {
        match self.shading {
            Shading::Full => Ok(geometry),
            Shading::Standard | Shading::Albedo => compact::pack(geometry),
        }
    }

    /// Each combination of maps is one more shader to translate, and this is a
    /// long one. So every part has all of them, plain where its model has none.
    fn dress(&self, material: &mut Material) {
        if self.shading != Shading::Full {
            let properties = material.properties_mut();
            properties
                .map
                .get_or_insert_with(|| Arc::clone(&self.white));
            // The common layout supplies white for missing vertex colours.
            // Keep strands cut out, while opaque texels pass unchanged.
            properties.side = super::Side::Double;
            properties.vertex_colors = true;
            properties.alpha_to_coverage = true;
            properties.alpha_test = properties.alpha_test.max(0.001);
            if self.shading == Shading::Albedo {
                *material = Material::Basic(MeshBasicMaterial {
                    properties: properties.clone(),
                });
            } else if let Material::Physical(m) = material {
                *material = Material::Standard(m.base.clone());
            }
        }
        let maps = match material {
            Material::Standard(m) => Some(m),
            Material::Physical(m) => Some(&mut m.base),
            _ => None,
        };
        if let Some(m) = maps {
            if self.shading == Shading::Standard {
                m.metallic_roughness_map
                    .get_or_insert_with(|| self.white.clone());
            }
            m.properties.map.get_or_insert_with(|| self.white.clone());
            m.normal_map.get_or_insert_with(|| self.flat.clone());
            m.occlusion_map.get_or_insert_with(|| self.white.clone());
            // `vesper_photographed` tells this from a photograph.
            m.emissive_map.get_or_insert_with(|| self.white.clone());
        }
        let properties = material.properties_mut();
        properties.fog = self.fog;
        properties.vertex_program = Some(self.color.clone());
        properties.shadow_program.clone_from(&self.shadow);
    }

    /// `around` is what the shader knows of the place the figure stands in, and reads
    /// from `buffers`: [`super::around`], or the fitting room. With `portraits` these are the
    /// programs for a figure that is one. Without them there are locks instead of hairs, and
    /// a warm edge of the shadows stands in for the light inside skin. They are two programs
    /// so that the many figures farther away need not pay for the size of this one.
    pub async fn new(
        gpu: &super::GpuApp,
        shadows: bool,
        material_guides: bool,
        around: &str,
        buffers: &[&super::GpuBuffer],
        portraits: Option<&Portraits>,
    ) -> Result<Self, String> {
        // The creator of a software adapter has the face of a portrait, and no more of it.
        let portrait = format!("const PORTRAIT:bool=STAGE||{};", portraits.is_some());
        // The renderer numbers all buffers first.
        let n = buffers.len();
        let shared = format!(
            "@group(1) @binding({n}) var<storage,read> whiskers:array<vec4<f32>>;
            @group(1) @binding({}) var skin_light:texture_2d<f32>;
            @group(1) @binding({}) var skin_sampler:sampler;",
            n + 1,
            n + 2,
        );
        let surface = [
            around,
            &portrait,
            include_str!("avatar/light.wgsl"),
            if material_guides {
                include_str!("avatar/skylight.wgsl")
            } else {
                "fn vesper_air(s:VertexOut,m:LitSurface)->LitSurface{return without_sky(s,m,.48);}"
            },
            match portraits {
                Some(_) => include_str!("avatar/scattered.wgsl"),
                None => "fn vesper_scatter(uv:vec2<f32>) {}",
            },
            include_str!("avatar/surface.wgsl"),
        ]
        .join("\n");
        let output = include_str!("avatar/output.wgsl");
        let (surface, output) = if material_guides {
            (
                super::graphics::guide_surface(&surface),
                super::graphics::guide_output(output),
            )
        } else {
            (surface, output.to_string())
        };

        let deform = match portraits {
            Some(_) => [
                &shared,
                include_str!("avatar/grown.wgsl"),
                include_str!("avatar/portrait.wgsl"),
            ]
            .join("\n"),
            None => include_str!("avatar/gameplay.wgsl").into(),
        };
        let mut inputs = buffers.to_vec();
        inputs.extend(portraits.map(|p| &p.whiskers));
        let color = ShaderProgram::with_surface(
            gpu.renderer(),
            &[
                include_str!("sunlight.wgsl"),
                include_str!("avatar/deform.wgsl"),
                &deform,
                include_str!("avatar/shade.wgsl"),
                include_str!("avatar/eye.wgsl"),
                include_str!("avatar/cloth.wgsl"),
                include_str!("avatar/condition.wgsl"),
            ]
            .join("\n"),
            &surface,
            &output,
            &inputs,
            portraits
                .map(|p| (&p.scatter.light, &p.scatter.sampler))
                .as_slice(),
        )
        .await
        .map_err(error)?;
        // The depth and color passes must agree on the final silhouette.
        let shadow = if shadows {
            Some(Arc::new(
                ShadowProgram::new(
                    gpu.renderer(),
                    &[
                        match portraits {
                            Some(_) => "const PORTRAIT:bool=true;",
                            None => "const PORTRAIT:bool=false;",
                        },
                        include_str!("avatar/deform.wgsl"),
                        include_str!("avatar/shadow.wgsl"),
                    ]
                    .join("\n"),
                )
                .await
                .map_err(error)?,
            ))
        } else {
            None
        };
        let plain = |rgba: [u8; 4]| Texture::from_rgba(1, 1, rgba.to_vec(), false).map(Arc::new);
        Ok(Self {
            color: Arc::new(color),
            shadow,
            white: plain([255; 4]).map_err(error)?,
            flat: plain([128, 128, 255, 255]).map_err(error)?,
            shading: Shading::Full,
            fog: buffers.is_empty(),
            portrait: portraits.is_some(),
        })
    }
}

pub(super) struct Models([Rc<Template>; 2]);

enum Model {
    Kael,
    Lyra,
}

impl Models {
    pub fn load(kael: Vec<u8>, lyra: Vec<u8>) -> Result<Self, String> {
        // The color atlases use JPEG. Normal and packed data stay lossless.
        distributed_game_three::three_rs_wasm::material::install_image_codecs();
        Ok(Self([
            decode(kael, Model::Kael)?,
            decode(lyra, Model::Lyra)?,
        ]))
    }

    /// Something to ask for every program with that either body can take.
    pub fn swatches(
        &self,
        scene: &mut Scene,
        parent: Object3D,
        shadows: bool,
        program: &Programs,
    ) -> Result<(), String> {
        // A software adapter translates while the picture waits: nothing in advance there.
        if program.shading == Shading::Full {
            for template in &self.0 {
                template.swatches(scene, parent, program, shadows)?;
            }
        }
        Ok(())
    }

    pub fn spawn(
        &self,
        scene: &mut Scene,
        parent: Object3D,
        index: usize,
        shadows: bool,
        program: &Programs,
    ) -> Result<Avatar, String> {
        let mount = scene.insert(NodeKind::Group);
        scene.add(parent, mount).map_err(error)?;
        let model = scene.insert(NodeKind::Group);
        scene.add(mount, model).map_err(error)?;
        // +Z in the GLB maps to the bow (+X). The mount supplies the game's
        // heading and, on water, the pitch and roll of the hull.
        scene.get_mut(model).map_err(error)?.quaternion = Quaternion::from_rotation_y(FRAC_PI_2);
        let (wardrobe, nodes) = self.0[index].bind(scene, model, program, shadows)?;
        let mixer = wardrobe.mixer();
        let travel = travel::Travel::new(scene, &nodes)?;
        let twist = crate::twist::Rig::new(scene, &nodes)?;
        // Bind-space -X is the keeper's right. Read the arm once before
        // the mixer applies a pose or the wardrobe scales the model.
        let (arm, _) =
            dynamics::anchor(scene, travel.right_arm(), Some(model), super::Vector3::ZERO)?;
        Ok(Avatar {
            arm_span: -arm.x,
            hair_span: None,
            practice_straps: false,
            mount,
            model,
            outfit: None,
            wardrobe,
            next_bound: 0,
            flight: 0.,
            lean: 0.,
            mixer,
            twist,
            trail: trail::Trail::new(scene, model, &nodes)?,
            performance: Default::default(),
            face: Default::default(),
            motion: Default::default(),
            dynamics: dynamics::Dynamics::new(scene, model, &travel, index)?,
            paired_dynamics: None,
            street: Default::default(),
            travel,
            solid: None,
            index,
            visible: false,
        })
    }
}

/// What they say to a player who comes by, and to an animal that they pet.
const HELLO: [&str; 4] = ["Hey.", "Hello there.", "How are you?", "Good to see you."];
const GOOD: &str = "Hey, buddy. Who's a good one?";

const TEE: &str = "Crew neck T-shirt";

// Both the mixer and the paired director reset the face. Compute its named
// movements and the lid shade together after the eyes have been posed.
// The same arm controls drive shoulder shape keys and the denim fold shader.
struct PoseDetails {
    sleeves: [[f32; 4]; 2],
    reach: f64,
    face: crate::face::Weights,
    build: [f64; 2],
    lids: [f32; 4],
}

impl PoseDetails {
    fn new(
        scene: &Scene,
        eye: Object3D,
        sleeves: [[f32; 4]; 2],
        reach: f64,
        face: crate::face::Weights,
        outfit: Outfit,
    ) -> Result<Self, String> {
        let build = [vesper::FACE, vesper::NOSE].map(|field| outfit.amount(field));
        let gaze = scene.get(eye).map_err(error)?.quaternion * super::Vector3::Z;
        let [upper, lower] = crate::face::lids(&face);
        // A lowered brow comes before the lid, and is as good as a lower one.
        let brow = 2. * face[crate::face::Move::brow_lowerer as usize];
        let lids = [
            upper - brow + 0.5 * build[0] + 0.2 * build[1],
            lower + 0.5 * build[0] + build[1],
            14.6 * gaze.y,
            14.6 * gaze.x,
        ]
        .map(|v| v as f32);
        Ok(Self {
            sleeves,
            reach,
            face,
            build,
            lids,
        })
    }

    fn fit(&self, features: &Features, name: &str, weights: &mut [f64]) {
        features.pose(name, weights, &self.face, self.build);
        if name.starts_with(TEE)
            || name.contains("_Front_")
            || name.starts_with("coat_")
            || name.starts_with("VestSleeve_")
            || name.starts_with("Tunic_")
        {
            // Two shape keys lift its arms, and what is sewn on goes with it.
            // Far away it only follows the joints.
            for (weight, arm) in weights.iter_mut().zip(&self.sleeves) {
                *weight = self.reach * crate::shirt_fit::lifted(arm[3]);
            }
        }
    }

    fn uniforms(&self, u: &mut [[f32; 4]; 16]) {
        if u[7][0] == 2. {
            u[10] = self.lids;
        }
        if u[8][3] == 32. {
            u[10..12].copy_from_slice(&self.sleeves);
        }
    }
}

const CLIPS: [&str; 5] = ["Idle", "Walk", "Slash", "Combo", "Flight"];

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// Resolve images by image index, not by the order of their buffer views.
// Only the two bundled, self-contained GLBs are accepted.
fn decode(bytes: Vec<u8>, model: Model) -> Result<Rc<Template>, String> {
    let asset = document(&bytes, 0..bytes.len())?;
    let images = images(&asset, &bytes)?
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect::<Vec<_>>();
    let features = Features::new(&asset)?;
    validate(
        import_animated(&asset, &[bytes], &images).map_err(error)?,
        model,
        features,
    )
}

fn document(bytes: &[u8], range: std::ops::Range<usize>) -> Result<gltf::Gltf, String> {
    let asset = bundle::model(bytes, range)?;
    if asset.skins().len() != 1
        || !CLIPS
            .iter()
            .all(|name| asset.animations().any(|a| a.name() == Some(*name)))
    {
        return Err("invalid Vesper avatar rig or animation set".into());
    }
    Ok(asset)
}

fn images<'a>(asset: &gltf::Gltf, bin: &'a [u8]) -> Result<Vec<&'a [u8]>, String> {
    asset
        .images()
        .map(|image| {
            let gltf::image::Source::View { view, .. } = image.source() else {
                return Err("external avatar texture".to_string());
            };
            bin.get(view.offset()..view.offset().saturating_add(view.length()))
                .ok_or_else(|| "invalid avatar texture view".to_string())
        })
        .collect()
}

fn validate(data: AnimatedGltf, model: Model, features: Features) -> Result<Rc<Template>, String> {
    // Track validation runs at instantiation. Reject a bad pack before it
    // can interrupt a live sync or replace the existing player models.
    let mut scene = Scene::new();
    let instance = data.instantiate(&mut scene).map_err(error)?;
    travel::Travel::new(&scene, &instance.nodes)?;
    for part in [
        "Sports_top",
        "Boxers",
        TEE,
        "Crew neck T-shirt fine",
        "Training_shorts",
        "Body_0",
        "Underlayer_0",
        "Tunic_Textile",
        "Blade_Metal",
        "Shield_Metal",
        "Roots",
        "Groom_15",
        "coat_2_Shell_Leather",
        "Trousers_Leather",
        "feet_6_Leather",
        "sword_5_Metal",
        "shield_3_Metal",
        "glasses_3_Glow_Steel",
    ] {
        if !instance
            .meshes
            .iter()
            .any(|&id| scene.get(id).is_ok_and(|m| m.name == part))
        {
            return Err(format!("missing Vesper part {part}"));
        }
    }
    crate::twist::Rig::new(&scene, &instance.nodes)?;
    let root = *instance.roots.first().ok_or("missing player root")?;
    trail::Trail::new(&scene, root, &instance.nodes)?;
    Template::new(scene, instance, model, features)
}

pub(super) struct Avatar {
    pub mount: Object3D,
    model: Object3D,
    arm_span: f64,
    hair_span: Option<f64>,
    practice_straps: bool,
    outfit: Option<Outfit>,
    wardrobe: Wardrobe,
    next_bound: usize,
    pub(super) flight: f64,
    lean: f64,
    twist: crate::twist::Rig,
    trail: trail::Trail,
    performance: crate::performance::Performance,
    pub(super) face: crate::face::Face,
    mixer: playback::Mixer,
    motion: crate::locomotion::Motion,
    travel: travel::Travel,
    /// What the last strike met, in the world.
    solid: Option<crate::melee::Solid>,
    dynamics: dynamics::Dynamics,
    paired_dynamics: Option<PairedDynamics>,
    street: street::Street,
    index: usize,
    pub visible: bool,
}

// Room animation sets up materials before both partners have been bound.
// Sample dynamic anchors only once, after the director places the head.
struct PairedDynamics {
    phase: f64,
    reduced: bool,
    reach: f64,
    near: f64,
    input: crate::secondary::Drivers,
    flash: f32,
    dt: f64,
    scarf: bool,
    clock: f64,
}

pub(super) struct Tick<'a> {
    pub entity: &'a super::Drawn,
    pub distance: f32,
    pub camera_distance: f64,
    pub dt: f64,
    pub reduced: bool,
    pub wind: super::Vector3,
    /// What a strike that begins now will meet, in the world.
    pub solid: Option<crate::melee::Solid>,
    pub contact: Option<crate::greeting::Contact>,
    /// Who looks at them in the creator, and how much they look back. They stand there for
    /// that alone.
    pub viewer: Option<(super::Vector3, f64)>,
}

impl Avatar {
    /// Three-rs skins every vertex on the CPU the first time a garment's
    /// bounding sphere is needed. Draw the whole figure immediately, then
    /// turn on per-part culling within a shared budget over subsequent frames.
    /// The hairs of a portrait are too many for that: see [`Self::hide_hair`].
    pub(super) fn cull_parts(
        &mut self,
        scene: &mut Scene,
        budget: &mut crate::room_window::SkinBudget,
    ) -> Result<(), String> {
        for &id in &self.wardrobe.shown[self.next_bound..] {
            let node = scene.get_mut(id).map_err(error)?;
            if self.wardrobe.is_hair(node) {
                self.next_bound += 1;
                continue;
            }
            if !node.frustum_culled
                && !budget.admit(node.geometry().map_or(0, |g| g.vertex_count()))
            {
                break;
            }
            node.frustum_culled = true;
            self.next_bound += 1;
        }
        Ok(())
    }

    /// The top of the pad in the player root after animation and scaling.
    pub(super) fn perch(&mut self, scene: &Scene, root: Object3D) -> Result<Option<Perch>, String> {
        let Some(outfit) = self.outfit else {
            return Ok(None);
        };
        let (shoulder, _) = dynamics::anchor(
            scene,
            self.travel.right_arm(),
            Some(root),
            super::Vector3::ZERO,
        )?;
        let hair = self.hair_span(scene, outfit)?;
        Ok(Some(Perch::fit(
            shoulder,
            self.heading(),
            outfit,
            self.arm_span,
            hair,
        )))
    }

    // Resolve the bind-space width only for a keeper with a bird.
    // Flyaways come and go with detail. Measure the solid backing so
    // a change of camera distance never shifts the foot placement.
    fn hair_span(&mut self, scene: &Scene, outfit: Outfit) -> Result<f64, String> {
        if let Some(span) = self.hair_span {
            return Ok(span);
        }
        let mut span = 0_f32;
        for &id in &self.wardrobe.shown {
            let part = scene.get(id).map_err(error)?;
            if outfit.fabric(&part.name) != 4. {
                continue;
            }
            // The locks of the model, also where a portrait has hairs.
            let locks = &self.wardrobe.template.mesh(&part.name)?.geometry;
            if let Some(super::Attribute::F32(p)) = locks.get_attribute("position") {
                let vertices = p.array().as_chunks::<3>().0;
                span = vertices.iter().map(|p| -p[0]).fold(span, f32::max);
            }
        }
        let span = f64::from(span);
        self.hair_span = Some(span);
        Ok(span)
    }

    /// The skin that lies on the atlas. The toes of open shoes do not.
    pub(super) fn skin(&self, scene: &Scene) -> Vec<Object3D> {
        let on_atlas = |name: &str| name == "Face" || name.starts_with("Body_");
        let shown = self.wardrobe.shown.iter().copied();
        shown
            .filter(|&id| scene.get(id).is_ok_and(|part| on_atlas(&part.name)))
            .collect()
    }

    pub(super) fn soles(
        &self,
        scene: &Scene,
        root: Object3D,
    ) -> Result<[[super::Vector3; 2]; 2], String> {
        self.travel.soles(scene, root)
    }

    pub(super) fn landed(&self) -> Option<usize> {
        self.motion.landed
    }

    pub(super) fn focus(&self, scene: &Scene) -> Result<super::Vector3, String> {
        self.dynamics.focus(scene)
    }

    pub(super) fn eyes(&self, scene: &Scene) -> Result<[super::Vector3; 2], String> {
        self.dynamics.eyes(scene)
    }

    pub(super) fn settled(&self) -> bool {
        self.travel.melee.settled()
    }

    fn whiskers(&self, scene: &Scene) -> Result<Vec<[f32; 4]>, String> {
        self.wardrobe.whiskers(scene)
    }

    /// Whether it can be a portrait with so large a part of its hairs at once. Those that have
    /// not grown yet `grow` makes in the meantime. It is what `setHairGrower` was given.
    pub(super) fn has_grown(&self, part: f64, grow: &js_sys::Function) -> Result<bool, String> {
        let Some(worn) = self.outfit else {
            return Ok(false);
        };
        // From afar it wears neither a beard nor what holds the hairs.
        let close = Outfit {
            close: true,
            ..worn
        };
        self.wardrobe.has_grown(close, part, grow)
    }

    /// From now on be a portrait, with hairs in place of locks: as large a part of all of
    /// them as it will ever need. Or with None a figure like the others. `programs` are those
    /// for that. With `grow`, as above, it keeps what it wears until other hair has grown.
    pub(super) fn portray(
        &mut self,
        scene: &mut Scene,
        programs: &Programs,
        hairs: Option<f64>,
        grow: Option<&js_sys::Function>,
    ) -> Result<(), String> {
        self.wardrobe.grow = grow.cloned();
        if self.wardrobe.portrait != hairs {
            self.wardrobe.change(scene, programs, hairs)?;
            self.next_bound = 0;
        }
        Ok(())
    }

    pub(super) fn is_portrait(&self) -> bool {
        self.wardrobe.portrait.is_some()
    }

    /// What part of all its hairs a portrait has at most.
    pub(super) fn hairs(&self) -> f64 {
        self.wardrobe.portrait.unwrap_or(0.)
    }

    /// A portrait out of view has no hairs to draw, and still casts their shadow.
    pub(super) fn hide_hair(&self, scene: &mut Scene) -> Result<(), String> {
        for &id in &self.wardrobe.shown {
            let node = scene.get_mut(id).map_err(error)?;
            if self.wardrobe.is_hair(node) {
                node.draw_range = Some(DrawRange {
                    start: 0,
                    count: Some(0),
                });
            }
        }
        Ok(())
    }

    /// Turn the hairs of a portrait to the eye, and draw some of them. The fewer they are, the
    /// wider: at this power neither the tone nor the outline of the hair changes much. Tell
    /// its skin and its beard where in the buffers of all portraits their own part is.
    fn show(
        &self,
        scene: &mut Scene,
        view: &View,
        tile: scatter::Tile,
        whiskers: f32,
    ) -> Result<(), String> {
        let most = self.hairs();
        let hairs = view.hairs.min(most);
        for &id in &self.wardrobe.shown {
            // What part of the hairs in the mesh to draw, and of all there are. The beard is few
            // triangles, and most of them a single hair, which cannot get much wider.
            let part = match scene.get(id).map_err(error)?.name.as_str() {
                "Beard" => Some([(2.5 * hairs).min(1.); 2]),
                name if name.starts_with("Flyaways_") => Some([hairs / most, hairs]),
                _ => None,
            };
            let eye = if part.is_some() {
                dynamics::within(scene, id, view.eye)?.as_vec3()
            } else {
                Default::default()
            };
            let node = scene.get_mut(id).map_err(error)?;
            let NodeKind::Mesh(mesh) = &mut node.kind else {
                continue;
            };
            let triangles = mesh.geometry.draw_count() as f64 / 3.;
            let u = &mut Arc::make_mut(&mut mesh.materials[0])
                .properties_mut()
                .vertex_uniforms;
            if let Some([here, all]) = part {
                node.draw_range = Some(DrawRange {
                    start: 0,
                    count: Some((triangles * here) as usize * 3),
                });
                u[7][1] = 1. + all.powf(-0.6) as f32;
                [u[0][3], u[1][3], u[3][1]] = eye.to_array();
            }
            if node.name == "Beard" {
                u[8][0] = whiskers;
            } else if matches!(u[7][0], 1. | 3.) {
                u[8][..3].copy_from_slice(&tile);
            }
        }
        Ok(())
    }

    /// Sample the current pose on cue, including during a carry or a fall.
    /// The contact point should not follow the standing height of a root.
    pub(super) fn sound_sources(&self, scene: &Scene) -> Result<[super::Vector3; 5], String> {
        let joint = |id| dynamics::anchor(scene, id, None, super::Vector3::ZERO).map(|a| a.0);
        let [left, right] = self.travel.hands();
        Ok([
            self.focus(scene)?,
            joint(self.travel.spine[2])?,
            joint(self.travel.hips)?,
            joint(left)?,
            joint(right)?,
        ])
    }

    /// The walker can be bent over, upside down or flat on the ground.
    /// Stay over their torso, clear of the head, back and lifted boots.
    pub(super) fn marker(&self, scene: &Scene) -> Result<super::Vector3, String> {
        let joint = |id| dynamics::anchor(scene, id, None, super::Vector3::ZERO).map(|a| a.0);
        let head = self.focus(scene)?;
        let hips = joint(self.travel.hips)?;
        let chest = joint(self.travel.spine[2])?;
        let mut p = chest.lerp(hips, 0.27);
        p.y = (head.y + 0.32).max(hips.y.max(chest.y) + 0.37);
        for id in self.travel.feet() {
            p.y = p.y.max(joint(id)?.y + 0.23);
        }
        Ok(p)
    }

    fn dress(&mut self, scene: &mut Scene, outfit: Outfit) -> Result<(), String> {
        // After `portray` it wears nothing. It may have gone out of view then, and come back as
        // it was before.
        if self.outfit == Some(outfit) && !self.wardrobe.shown.is_empty() {
            return Ok(());
        }
        let root = scene.get_mut(self.model).map_err(error)?;
        root.scale = super::Vector3::from_array(outfit.scale());
        root.matrix_world_needs_update = true;
        let (target, base) = outfit.skin();
        let skin =
            Color(Color::from_hex(target).0 / Color::from_hex(base).0 * self.wardrobe.exposure()?);
        self.wardrobe.equip(scene, outfit)?;
        self.next_bound = 0;
        let cut = outfit.kit.haircut(outfit.look);
        if self
            .outfit
            .is_some_and(|old| old.kit.haircut(old.look) != cut)
        {
            self.hair_span = None;
        }
        let portrait = self.is_portrait();
        let mut shown = self.wardrobe.shown.iter();
        let face = shown.find_map(|id| scene.get(*id).ok().filter(|node| node.name == "Face"));
        let joints = face.and_then(|face| face.skin.clone());
        for id in self.wardrobe.shown.clone() {
            let node = scene.get_mut(id).map_err(error)?;
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                self.wardrobe.template.patterns.fit(
                    &node.name,
                    &mut mesh.geometry,
                    &mut node.morph_weights,
                    self.index,
                    outfit.physique,
                )?;
                let mut kind = outfit.fabric(&node.name);
                let style = match node.name.as_str() {
                    "Braided_knot" | "Flyaways_1" => 1.,
                    "Side_part" | "Flyaways_2" => 2.,
                    "Ponytail" | "Flyaways_4" => 4.,
                    "Mohawk" | "Flyaways_5" => 5.,
                    "Face" | "Roots" => cut as f32,
                    n if n.starts_with("Groom_") || n.starts_with("Flyaways_") => cut as f32,
                    n if n.starts_with("Trousers") || n.starts_with("legs_") => {
                        outfit.kit.get(vesper::LEGS) as f32
                    }
                    // Sewn denim: uv2.y is the distance to a seam.
                    "coat_4_Shell_Textile" => 32.,
                    // Draped jersey: uv is its pattern.
                    n if n.starts_with(TEE) => 33.,
                    n if n.starts_with("coat_") => outfit.kit.get(vesper::COAT) as f32,
                    n if n.contains("_Glow_") => 30.,
                    n if n.contains("_Lens_") => 31.,
                    "Training_shorts" | "Brows" => 1.,
                    "Lash" => 2.,
                    _ => 0.,
                };
                if portrait && node.name == "Beard" {
                    // Every hair of it, on the joints of the skin. Their shadow on that is in
                    // shade.wgsl: a lamp cannot tell hairs so close to it from the skin.
                    kind = 5.;
                    node.skin = joints.clone();
                    node.cast_shadow = false;
                    // After all else, for what is behind it has no depth of it to go by
                    // (`Programs::comb`).
                    node.render_order = 1;
                }
                // Its hairs are all of the hair of a portrait. But a loc is a lock.
                if portrait && kind == 5. {
                    self.wardrobe.comb(&node.name, false, mesh)?;
                } else if portrait && kind == 4. && cut != 12 {
                    // In place of the locks that the pit draws, some hairs cast the shadow
                    // of all. The engine takes the range of a node for the picture, and
                    // draws all of it for a lamp.
                    node.visible = node.cast_shadow;
                    if node.visible {
                        kind = 5.;
                        node.draw_range = Some(DrawRange {
                            start: 0,
                            count: Some(0),
                        });
                        self.wardrobe
                            .comb(&format!("Flyaways_{style}"), true, mesh)?;
                    }
                }
                if kind == 1. && portrait {
                    mesh.geometry = self.wardrobe.template.lit_face.clone();
                }
                self.wardrobe.compact_mesh(&mut mesh.geometry)?;
                let properties = Arc::make_mut(&mut mesh.materials[0]).properties_mut();
                if matches!(node.name.as_str(), "Face" | "Toes") || node.name.starts_with("Body_") {
                    properties.color = skin;
                }
                let mut pigment = outfit.pigment(&node.name);
                if portrait && pigment[3] == 6. {
                    // No paint under a beard that is grown (shade.wgsl).
                    pigment[3] = 9.;
                }
                properties.vertex_uniforms[6] = pigment;
                properties.vertex_uniforms[7][0] = kind;
                let hair = (4. ..=5.).contains(&kind) || node.name.starts_with("Hairline");
                properties.vertex_uniforms[7][1] = if portrait && hair {
                    2.
                } else {
                    f32::from(outfit.close)
                };
                let channel = |shift: u32| ((target >> shift) & 255) as f32 / 255.;
                properties.vertex_uniforms[8] = [channel(16), channel(8), channel(0), style];
                properties.vertex_uniforms[9][3] =
                    outfit.wear_slot(&node.name).map_or(-1., |slot| slot as f32);
            }
        }
        self.travel.equip(outfit);
        self.outfit = Some(outfit);
        Ok(())
    }

    pub(super) fn blade_visible(&self) -> bool {
        self.visible && self.outfit.is_some_and(|o| o.kit.has(SWORD) && !o.stowed)
    }

    pub fn count(&self, stats: &mut [u32; 13]) {
        if self.visible {
            stats[0] += 1;
            stats[1 + self.index] += 1;
            stats[3] += u32::from(self.mixer.actions[1].weight > 0.05);
            let attacking = self.mixer.actions[2].weight > 0. || self.mixer.actions[3].weight > 0.;
            stats[4] += u32::from(attacking);
            for (count, active) in stats[5..].iter_mut().zip(self.performance.active()) {
                *count += u32::from(active);
            }
            if attacking {
                stats[7 + usize::from(self.travel.melee.cut())] += 1;
            }
            stats[11] += u32::from(self.travel.melee.guarding());
            stats[12] += u32::from(self.is_portrait());
        }
    }

    pub(super) fn carry(&mut self, pose: Option<crate::firearms::carry::Carry>) {
        self.travel.firearm = pose;
    }

    pub(super) fn greeting(&self) -> (f64, f64) {
        let stature = if self.index == 0 { 1. } else { 0.934 };
        let height = self.outfit.map_or(1., |o| o.scale()[1]);
        (self.travel.visit.framing(), stature * height)
    }

    pub(super) fn heading(&self) -> f64 {
        self.motion.heading
    }

    pub fn update(
        &mut self,
        scene: &mut Scene,
        pose: &crate::pose::Uniforms,
        tick: Tick<'_>,
        surface: impl Fn(f64, f64) -> Option<f64>,
    ) -> Result<(), String> {
        let Tick {
            entity,
            distance,
            camera_distance,
            dt,
            reduced,
            wind,
            solid,
            contact,
            viewer,
        } = tick;
        let fighting = (entity.fight.is_some() && !entity.street_free)
            || entity.stumble > 0
            || entity.knockdown > 0;
        // A standing throw releases the other skeleton onto its own
        // grounded track. Blend from the actual landing, even though
        // both sides of that transition are still combat poses. Running
        // hits already share the exact same fall on either side.
        let landing = entity.knockdown > 0 && self.street.time == 0. && self.street.active;
        let switching = fighting != self.street.active || landing;
        if switching {
            let from = self
                .outfit
                .is_some()
                .then(|| street::Transition::capture(self, scene, fighting))
                .transpose()?;
            self.street.begin(fighting, from);
            if !fighting {
                self.street.restore_shield(scene)?;
            }
            self.travel.support = Default::default();
            self.trail
                .update(scene, entity, &self.motion, &self.travel.melee, true)?;
        }
        self.street.advance(
            dt,
            entity.stumble.max(entity.knockdown),
            entity.knockdown > 0 && entity.hp > 0.,
        );
        let on_foot =
            !entity.airborne && !entity.dead && entity.travel & game_sim::mobpit::living::MODE == 0;
        let stepping = on_foot
            && !fighting
            && entity.dash == 0
            && entity.drive == 0
            && entity.pilot.is_none()
            && entity.reach.is_none()
            && self.travel.firearm.is_none();
        // Local prediction may start an attack or traversal before the
        // room cancels its greeting. Give the action both hands at once.
        if !stepping || entity.swing > 0 || entity.shot > 0 || entity.defense > 0 {
            self.travel.visit = Default::default();
        } else {
            let before = self.travel.visit.hands_busy();
            let stamp = if entity.vx.hypot(entity.vy) < 0.12 {
                game_sim::mobpit::companion::greeting(entity.pet_status)
            } else {
                0
            };
            self.travel.visit.advance(
                entity.companion(),
                stamp,
                contact,
                if entity.held { 0. } else { dt },
                reduced,
            );
            if self.travel.visit.hands_busy() && !before {
                self.face.say(Line::read(GOOD));
            }
        }
        let outfit = Outfit {
            look: entity
                .look
                .unwrap_or_else(|| vesper::starter(if self.index == 0 { "Kael" } else { "Lyra" })),
            kit: {
                let gear = entity.gear.unwrap_or(vesper::EVERYDAY);
                // Street actions use bare hands without changing saved gear.
                if entity.fight.is_some()
                    || entity.street_ready
                    || self.travel.firearm.is_some()
                    || self.travel.visit.hands_busy()
                {
                    Kit(vesper::SHIELD.set(SWORD.set(gear, 0), 0))
                } else {
                    Kit(gear)
                }
            },
            physique: entity.physique,
            close: self.is_portrait()
                || camera_distance
                    < if self.outfit.is_some_and(|o| o.close) {
                        10.
                    } else {
                        8.
                    },
            stowed: entity.pilot.is_some()
                || entity.drive != 0
                || entity.reach.is_some()
                || (pose[1][2] < 0. && pose[4][0] + pose[4][1] + pose[4][2] >= 0.5),
            fine: self.is_portrait(),
        };
        let outfit = match (self.wardrobe.portrait, &self.wardrobe.grow, self.outfit) {
            (Some(part), Some(grow), Some(worn))
                if worn != outfit && !self.wardrobe.has_grown(outfit, part, grow)? =>
            {
                // It may have become a portrait just now.
                Outfit {
                    close: true,
                    fine: true,
                    ..worn
                }
            }
            _ => outfit,
        };
        self.dress(scene, outfit)?;
        let armed = outfit.kit.has(SWORD);
        let length = self.travel.leg_length();
        self.motion.advance(
            crate::locomotion::Sample {
                distance: distance.into(),
                velocity: [entity.vx.into(), entity.vy.into()],
                face: entity.face.into(),
                held: entity.held,
                grounded: on_foot,
                attacking: entity.swing > 0,
                // Aiming independently of the movement stick also applies to
                // the controlled player's guard and directional dodge.
                replica: !entity.mine
                    || entity.street_facing
                    || fighting
                    || entity.defense > 0
                    || entity.dash > 0
                    || self.travel.melee.evading(),
                strike: pose[1][2] == 0.,
            },
            dt,
            length,
        );
        let mount = scene.get_mut(self.mount).map_err(error)?;
        mount.position = super::Vector3::ZERO;
        mount.quaternion =
            Quaternion::from_rotation_y(if entity.drive != 0 || entity.reach.is_some() {
                f64::from(entity.face)
            } else {
                self.motion.heading
            });
        let clock = f64::from(pose[0][0]);
        let [_, dead, phase, _] = pose[2].map(f64::from);
        let (attack, time) = self.motion.slash();
        let attack = attack * (1. - dead);
        let moving = self.motion.moving * (1. - dead) * (1. - f64::from(entity.tumble));
        let walk = moving * (1. - attack);
        if !entity.held {
            let flying = entity.travel & living::FLYING != 0 && outfit.kit.flight() && !entity.dead;
            self.flight += (f64::from(flying) - self.flight) * (1. - (-dt * 11.).exp());
            let speed = f64::from(entity.vx.hypot(entity.vy));
            self.lean += ((speed / 4.5).min(1.) - self.lean) * (1. - (-dt * 6.).exp());
            if stepping
                && entity.tumble == 0.
                && !self.travel.melee.evading()
                && !self.travel.visit.hands_busy()
            {
                self.travel.support.advance(
                    trail::origin(entity),
                    self.motion.heading,
                    super::Vector3::new(entity.vx.into(), 0., -f64::from(entity.vy)),
                    dt,
                    reduced,
                );
            } else {
                self.travel.support = Default::default();
            }
            self.travel.melee.advance(
                crate::melee::Action {
                    combo: entity.combo,
                    defense: entity.defense,
                    dashing: entity.dash > 0,
                    direction: f64::from(entity.vy.atan2(entity.vx) - entity.face),
                    strike: pose[1][2] == 0.,
                    on_foot,
                },
                dt,
            );
            if pose[1][2] == 0. {
                self.solid = solid;
            }
            self.travel.melee.solid = self.solid.and_then(|solid| {
                let feet = trail::origin(entity);
                self.travel.before(solid, feet, self.motion.heading)
            });
            let calm = self.performance.calm();
            self.performance.advance(
                crate::performance::Events {
                    hp: entity.hp,
                    shot: entity.shot,
                    dash: entity.dash,
                    vz: entity.vz.into(),
                    air: entity.airborne,
                    dead: entity.dead,
                },
                dt,
                attack,
            );
            // The health snapshot can arrive ahead of the paired pose.
            // Wait for contact on its playback clock before showing pain.
            self.face.answer(&crate::face::Events {
                hurt: !fighting && self.performance.pain() == 1.,
                startled: calm,
                strikes: !fighting && attack > 0.2,
                guards: !fighting && entity.defense > 0,
                threat: match entity.raider {
                    Some(_) if entity.state == 2 => 0.2 + entity.tele / 320.,
                    Some(_) => 0.2,
                    None => 0.,
                },
                strains: entity.dash > 0 || entity.reach.is_some(),
                plunges: entity.airborne && !flying && entity.vz < -11.,
                weak: entity.kind == super::ActorKind::Player && entity.hp < 25.,
                greets: !fighting
                    && (self.travel.visit.hands_busy() || self.travel.sidewalk.greets().is_some()),
            });
            if let Some(text) = &entity.say {
                self.face.say(Line::read(text));
            }
            self.face
                .advance(dt, phase, self.performance.falling(), reduced);
        }
        let sidewalk = entity.sidewalk.filter(|_| {
            !reduced
                && on_foot
                && entity.tumble == 0.
                && entity.drive == 0
                && entity.pilot.is_none()
                && entity.passage.is_none()
                && entity.reach.is_none()
                && entity.dash == 0
                && entity.swing == 0
                && entity.shot == 0
                && entity.defense == 0
                && attack < 0.01
                && self.travel.firearm.is_none()
                && !self.travel.visit.hands_busy()
                && self.performance.pain() < 0.01
                && !self.performance.active().into_iter().any(|active| active)
        });
        if reduced {
            self.travel.sidewalk.reset();
        } else {
            let before = self.travel.sidewalk.greets();
            self.travel.sidewalk.advance(
                sidewalk,
                self.motion.heading,
                dt,
                entity.held,
                1. - super::flight::ramp(12., 18., camera_distance),
            );
            if let (None, Some(true), Some(who)) =
                (before, self.travel.sidewalk.greets(), entity.sidewalk)
            {
                let line = HELLO[who.key as usize % HELLO.len()];
                self.face.say(Line::read(line));
            }
        }
        self.performance.idle_advance(
            crate::performance::IdleCue {
                enabled: !reduced
                    && viewer.is_none()
                    && outfit.close
                    && on_foot
                    && !armed
                    && !outfit.kit.has(vesper::SHIELD)
                    && entity.tumble == 0.
                    && entity.drive == 0
                    && entity.pilot.is_none()
                    && entity.passage.is_none()
                    && entity.reach.is_none()
                    && entity.dash == 0
                    && entity.swing == 0
                    && entity.shot == 0
                    && entity.defense == 0
                    && attack < 0.001
                    && self.travel.firearm.is_none()
                    && !self.travel.visit.hands_busy(),
                held: entity.held,
                moving: moving.max(f64::from(entity.vx.hypot(entity.vy)) / 0.85),
                seconds: clock,
                phase,
                social: sidewalk.is_some(),
            },
            dt,
        );
        let [idle, gait, slash, combo, flight, eyes] = &mut self.mixer.actions;
        idle.time = clock + phase / TAU * idle.duration;
        eyes.time = idle.time;
        flight.weight = self.flight * (1. - dead) * (1. - attack);
        // Sample the authored hover when stationary, then the lift and
        // bank keys as horizontal speed increases. The room supplies Z.
        flight.time = 0.16 + 2.37 * self.lean + (0.14 + 0.5 * self.lean) * (clock * 1.8).sin();
        idle.weight = (1. - walk - attack).max(0.) * (1. - self.flight);
        gait.time = self.motion.phase * gait.duration;
        gait.weight = walk * (1. - self.flight);
        slash.time = time;
        slash.weight = if armed { attack } else { 0. };
        combo.time = self
            .travel
            .melee
            .punch_time(self.motion.attack_time.unwrap_or(0.));
        combo.weight = if armed { 0. } else { attack };
        let flying = flight.weight;
        // A pilot grips each control independently. On foot both free hands
        // curl loosely as the elbows drive into a run.
        let curl = 0.54 * self.motion.run() * walk * (1. - self.travel.melee.brace());
        let fists = self.travel.melee.square_up(
            on_foot
                && entity.street_ready
                && !armed
                && entity.drive == 0
                && self.travel.free_hands(),
            dt,
        );
        let hold = entity
            .pilot
            .map(|ride| {
                ride.path()
                    .fingers(ride.ignition)
                    .map(crate::sparring::Hand::new)
            })
            .or_else(|| {
                ((curl.max(fists) > 0.001) && self.travel.free_hands())
                    .then_some([crate::sparring::Hand::ready(curl, fists); 2])
            });
        self.mixer.update(
            &self.wardrobe.template.playback,
            scene,
            armed || self.travel.firearm.is_some(),
            hold,
        )?;
        self.twist.decode(scene)?;
        self.travel.bearing = self.face.head;
        self.travel.animate(
            scene,
            &self.motion,
            &self.performance,
            pose,
            flying,
            surface,
        )?;
        if let Some(ride) = entity.pilot {
            self.travel
                .board_aircraft(scene, self.mount, ride, self.motion.heading)?;
        } else if let Some(kind) = game_sim::mobpit::street::Drive(entity.drive).kind() {
            if !kind.enclosed() {
                self.travel.ride(scene, kind, entity.ride)?;
            }
            if let Some(passage) = entity.passage {
                self.travel.board(scene, kind, entity.ride, passage)?;
            }
        } else if let Some(reach) = entity.reach {
            self.travel.pull(scene, reach)?;
        }
        self.travel.constrain(scene)?;
        let sleeves = self.travel.sleeves(scene)?;
        let reach = 1. - super::flight::ramp(7., 9., camera_distance);
        self.twist.apply(scene, None)?;
        self.travel.mount_sword(scene, false)?;
        if !fighting {
            self.street.joints(scene)?;
        }
        self.trail
            .lift(scene, if reduced { 0. } else { flying }, self.lean, clock)?;
        if !fighting {
            self.trail
                .update(scene, entity, &self.motion, &self.travel.melee, reduced)?;
        }
        use vesper::condition::{Body, SOIL, SOOT, SWEAT, WATER};
        let body = Body(entity.condition);
        let bruises: [f32; 4] = std::array::from_fn(|i| body.strength(i));
        let side = if bruises[0].max(bruises[2]) > bruises[1].max(bruises[3]) {
            -1.
        } else {
            1.
        };
        let forward = if bruises[0].max(bruises[1]) >= bruises[2].max(bruises[3]) {
            -1.
        } else {
            1.
        };
        let wet = body
            .strength(WATER)
            .max(((pose[2][3] - 0.97) / 0.58).clamp(0., 1.));
        let gust = 0.76 + 0.16 * (2.13 * clock + phase).sin() + 0.09 * (5.71 * clock + phase).sin();
        let input = crate::secondary::Drivers {
            velocity: super::Vector3::new(
                entity.vx.into(),
                entity.vz.into(),
                -f64::from(entity.vy),
            ),
            wind: wind * gust,
            impact: super::Vector3::new(0.81 * side, 0.1, 0.59 * forward),
            style: outfit.kit.haircut(outfit.look),
            enabled: !reduced && outfit.close,
            detail: viewer.is_none(),
            held: entity.held,
            wet: wet.into(),
            ..Default::default()
        };
        let scarf = outfit.kit.get(vesper::NECK) == 1;
        let flash = pose[3][0];
        // From farther away nobody sees what a face does, and it costs the time of every key.
        let near = 1. - super::flight::ramp(12., 16., camera_distance);
        let shape = if fighting {
            self.paired_dynamics = Some(PairedDynamics {
                phase,
                reduced,
                reach,
                near,
                input,
                flash,
                dt,
                scarf,
                clock,
            });
            None
        } else {
            self.paired_dynamics = None;
            Some(self.dynamics.update(
                scene,
                self.model,
                input,
                flash,
                dt,
                scarf.then_some(clock),
            )?)
        };
        let time = if input.enabled { clock as f32 } else { 0. };
        // A skinned part's cached bounds come from its first pose. The
        // standing head can be outside the frame while the kneeling head
        // is in the centre. Draw nearby players' skins as a unit through
        // hand contact and release. Residents keep their own culling budget.
        let reaching = outfit.close && self.travel.visit.hands_busy();
        if let Some((point, much)) = viewer {
            self.travel.regard(scene, point, much)?;
        }
        let sleeves = if fighting {
            sleeves
        } else {
            self.street.sleeves(sleeves)
        };
        let details = PoseDetails::new(
            scene,
            self.travel.eyes[0],
            sleeves,
            reach,
            self.face.weights.map(|w| w * near),
            outfit,
        )?;
        let features = &self.wardrobe.template.features;
        for (i, &id) in self.wardrobe.shown.iter().enumerate() {
            let mesh = scene.get_mut(id).map_err(error)?;
            if entity.kind != super::ActorKind::Resident && mesh.skin.is_some() {
                mesh.frustum_culled =
                    !reaching && i < self.next_bound && !self.wardrobe.is_hair(mesh);
            }
            if self.is_portrait() && mesh.name == "Beard" {
                // It has no keys of its own (`Wardrobe::whiskers`).
                mesh.morph_weights.clear();
            }
            details.fit(features, &mesh.name, &mut mesh.morph_weights);
            if let NodeKind::Mesh(m) = &mut mesh.kind {
                super::apply_pose(m, pose);
                let u = &mut Arc::make_mut(&mut m.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                // Keep skin and clothing readable through a street hit.
                // Only limit the tint. Hair and fabric still get the full
                // impulse from the damage sample above.
                if fighting {
                    u[3][0] = flash.min(0.055);
                }
                u[7][2] = wet;
                u[7][3] = body.strength(SWEAT);
                u[1] = bruises;
                u[9][0] = body.strength(SOIL);
                u[9][1] = body.strength(SOOT);
                let piece = u[9][3];
                u[9][2] = if piece < 0. {
                    0.
                } else {
                    ((entity.wear >> (4 * piece as u32)) & 15) as f32
                };
                if let Some(guides) = &shape {
                    dynamics::uniforms(guides, u, time);
                }
                details.uniforms(u);
            }
        }
        Ok(())
    }
}

impl Avatar {
    pub(super) fn outfit_scale(&self) -> super::Vector3 {
        self.outfit.map_or(super::Vector3::ONE, |o| {
            super::Vector3::from_array(o.scale())
        })
    }

    pub(super) fn chest_vertices(
        &self,
        scene: &Scene,
    ) -> Result<crate::sparring::clothesline::Chest, String> {
        let mut chest = crate::sparring::clothesline::Chest::default();
        let Some(outfit) = self.outfit else {
            return Ok(chest);
        };
        for &id in &self.wardrobe.shown {
            let part = scene.get(id).map_err(error)?;
            if let Some(super::Attribute::F32(p)) =
                part.geometry().and_then(|g| g.get_attribute("position"))
            {
                chest.add(outfit, &part.name, p.array().as_chunks::<3>().0);
            }
        }
        Ok(chest)
    }

    pub(super) fn measurements(&self, scene: &Scene) -> Result<crate::sparring::Body<'_>, String> {
        self.travel.body(scene)
    }

    /// The renderer compacts each mesh to its own bone palette. Walk the
    /// entire skeleton for review, even when an outfit hides part of it.
    pub(super) fn practice_joints(&self, scene: &Scene) -> Result<Vec<Object3D>, String> {
        let mut joints = vec![self.travel.hips];
        let mut index = 0;
        while let Some(&id) = joints.get(index) {
            for &child in scene.get(id).map_err(error)?.children() {
                if !scene.get(child).map_err(error)?.name.starts_with("Socket_") {
                    joints.push(child);
                }
            }
            index += 1;
        }
        Ok(joints)
    }

    /// Both bodies live under a common, fixed training mount. Use the same
    /// visible outfit, face channels, finger grips and twist bones as play.
    pub(super) fn practice(
        &mut self,
        scene: &mut Scene,
        pose: &crate::sparring::Pose,
        clock: f64,
        reaction: Reaction,
    ) -> Result<(), String> {
        use game_sim::vesper::{DYE, LEGS, TRIM};
        let first = self.index == 0;
        let look = vesper::starter(if first { "Kael" } else { "Lyra" });
        let look = DYE.set(look, if first { 4 } else { 5 });
        let look = TRIM.set(look, if first { 1 } else { 0 });
        let armed = pose.equipment == game_sim::mobpit::sparring::Equipment::SwordShield;
        let everyday = LEGS.set(vesper::EVERYDAY, 1);
        let kit = Kit(if armed {
            vesper::SHIELD.set(SWORD.set(everyday, 1), 2)
        } else {
            everyday
        });
        self.dress(
            scene,
            Outfit {
                look,
                kit,
                physique: 0,
                fine: false,
                close: true,
                stowed: false,
            },
        )?;
        self.place_pair(scene, pose, clock, false, reaction)
    }

    pub(super) fn street_fall(
        &mut self,
        scene: &mut Scene,
        bank: &crate::sparring::Bank,
        entity: &super::Drawn,
        reduced: bool,
    ) -> Result<(), String> {
        let t = self.street.time;
        let rig = self.measurements(scene)?;
        let pose = if entity.knockdown != 0 {
            crate::sparring::clothesline::recovery(bank, &rig, t)
        } else {
            crate::sparring::stumble::sample(bank, &rig, t)
        };
        let yaw = f64::from(entity.face);
        let clock = t / f64::from(game_sim::mobpit::sparring::HZ);
        self.street_pose(scene, &pose, clock, yaw, Reaction::default())?;
        self.practice_effects(scene, &pose, reduced)
    }

    pub(super) fn street_pose(
        &mut self,
        scene: &mut Scene,
        pose: &crate::sparring::Pose,
        clock: f64,
        mount_yaw: f64,
        reaction: Reaction,
    ) -> Result<(), String> {
        let mount = scene.get_mut(self.mount).map_err(error)?;
        mount.position = super::Vector3::ZERO;
        mount.quaternion = Quaternion::from_rotation_y(mount_yaw);
        mount.matrix_world_needs_update = true;
        self.place_pair(scene, pose, clock, true, reaction)
    }

    fn place_pair(
        &mut self,
        scene: &mut Scene,
        pose: &crate::sparring::Pose,
        clock: f64,
        street: bool,
        mut reaction: Reaction,
    ) -> Result<(), String> {
        let armed = pose.equipment == game_sim::mobpit::sparring::Equipment::SwordShield;
        for (slot, action) in self.mixer.actions.iter_mut().enumerate() {
            action.time = clock;
            action.weight = f64::from(slot == 0 || slot == CLIPS.len());
        }
        self.mixer.update(
            &self.wardrobe.template.playback,
            scene,
            false,
            Some(pose.hands),
        )?;
        self.twist.decode(scene)?;
        let body = self.travel.body(scene)?;
        if armed && street {
            self.street.fit_shield(scene, &self.wardrobe.shown, &body)?;
        } else if armed && !self.practice_straps {
            // Wardrobe nodes are retained across changes of kit. Fit the
            // practice instance once and keep the shared room mesh intact.
            for &id in &self.wardrobe.shown {
                let node = scene.get_mut(id).map_err(error)?;
                if node.name != "shield_2_Leather" {
                    continue;
                }
                let NodeKind::Mesh(mesh) = &mut node.kind else {
                    continue;
                };
                let geometry = Arc::make_mut(&mut mesh.geometry);
                let Some(super::Attribute::F32(p)) = geometry.attributes.get_mut("position") else {
                    return Err("missing practice shield brackets".into());
                };
                crate::sparring::fit_straps(&body, p.array_mut());
                geometry.bounding_box = None;
                geometry.bounding_sphere = None;
                self.practice_straps = true;
            }
        }
        // The director owns the shared, horizontal coordinates in metres.
        // Cancel only the wardrobe's root displacement scaling so differences
        // in build cannot move the partners apart on the mat.
        let scale = scene.get(self.model).map_err(error)?.scale;
        let mut hips = body.rest + pose.frame.hips;
        hips.x /= scale.x;
        hips.z /= scale.z;
        let shield = armed.then(|| crate::sparring::shield_mount(body.arms));
        self.travel.place(scene, hips, &pose.frame)?;
        let sleeves = self.travel.sleeves(scene)?;
        self.twist.apply(scene, shield)?;
        self.travel.mount_sword(scene, armed)?;
        let sleeves = if street {
            self.street.joints(scene)?;
            self.street.sleeves(sleeves)
        } else {
            sleeves
        };
        let outfit = self.outfit.ok_or("missing paired outfit")?;
        let (reach, near, phase, still) = self
            .paired_dynamics
            .as_ref()
            .map_or((1., 1., self.index as f64 * 4., true), |frame| {
                (frame.reach, frame.near, frame.phase, frame.reduced)
            });
        // Keep a little of the clip's strain during a release or stumble.
        // Sample the same speech and blink state without advancing either.
        reaction.effort = reaction.effort.max(0.2 * pose.strain);
        let down = if pose.knocked_out {
            1.
        } else {
            self.performance.falling()
        };
        let (face, _) = self.face.sample(phase, down, still, reaction);
        let details = PoseDetails::new(
            scene,
            self.travel.eyes[0],
            sleeves,
            reach,
            face.map(|w| w * near),
            outfit,
        )?;
        let guides = if let Some(frame) = self.paired_dynamics.take() {
            let guides = self.dynamics.update(
                scene,
                self.model,
                frame.input,
                frame.flash,
                frame.dt,
                frame.scarf.then_some(frame.clock),
            )?;
            Some((
                guides,
                if frame.input.enabled {
                    frame.clock as f32
                } else {
                    0.
                },
            ))
        } else {
            None
        };
        let features = &self.wardrobe.template.features;
        for id in &self.wardrobe.shown {
            let node = scene.get_mut(*id).map_err(error)?;
            if node.skin.is_some() {
                node.frustum_culled = false;
            }
            details.fit(features, &node.name, &mut node.morph_weights);
            if let NodeKind::Mesh(mesh) = &mut node.kind {
                let uniforms = &mut Arc::make_mut(&mut mesh.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                if let Some((shape, time)) = &guides {
                    dynamics::uniforms(shape, uniforms, *time);
                }
                details.uniforms(uniforms);
            }
        }
        Ok(())
    }
}
