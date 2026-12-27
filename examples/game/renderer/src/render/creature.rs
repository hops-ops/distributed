//! Monsters on the screen: a skeleton of scene nodes, the hide, the horn and
//! the eyes skinned to it, and the pose every frame.
use super::*;
use crate::creature::{Creature, Drive, Kind, Skinned, BONES};
use distributed_game_three::three_rs_wasm::scene::Instance;
use distributed_game_three::three_rs_wasm::{
    deformation::Skin, material::MeshStandardMaterial, math::Matrix4, scene::Scene,
    shadow::ShadowProgram,
};

/// How many different creatures of a kind there are: a seed picks one. Each
/// is meshed once, the first time it is seen.
const VARIANTS: u32 = 6;
/// How many shells the fur is drawn in at most, next to the eye.
const SHELLS: usize = 10;

/// How many shells the fur is drawn in from `distance` metres: the locks
/// run together into a pelt long before they are out of sight.
fn shells(distance: f32) -> u32 {
    match distance {
        d if d < 6. => SHELLS as u32,
        d if d < 12. => 6,
        d if d < 24. => 3,
        _ => 1,
    }
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The material every creature's meshes start from.
pub(super) async fn material(gpu: &GpuApp, field: &GpuBuffer) -> Result<Arc<Material>, String> {
    let mut hide = MeshStandardMaterial::default();
    hide.properties.vertex_colors = true;
    let program = ShaderProgram::with_surface(
        gpu.renderer(),
        concat!(
            include_str!("climate.wgsl"),
            "\n",
            include_str!("hide.wgsl")
        ),
        concat!(
            include_str!("cavern.wgsl"),
            "\n",
            include_str!("hide-surface.wgsl")
        ),
        "fn transform_output(c:vec4<f32>)->vec4<f32>{return cave_air(c);}",
        &[field],
        &[],
    )
    .await
    .map_err(error)?;
    hide.properties.vertex_program = Some(Arc::new(program));
    hide.properties.shadow_program = Some(Arc::new(
        ShadowProgram::new(
            gpu.renderer(),
            "fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}\n\
             fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{return base;}",
        )
        .await
        .map_err(error)?,
    ));
    Ok(Arc::new(Material::Standard(hide)))
}

fn geometry(mesh: &Skinned) -> Result<Arc<BufferGeometry>, String> {
    let mut g = BufferGeometry::default();
    for (name, values, size) in [
        ("position", &mesh.positions, 3),
        ("normal", &mesh.normals, 3),
        ("color", &mesh.colors, 3),
        ("uv", &mesh.uvs, 2),
        ("uv1", &mesh.marks, 2),
        ("skinWeight", &mesh.weights, 4),
    ] {
        g.set_attribute(
            name,
            Attribute::F32(BufferAttribute::new(values.clone(), size, false).map_err(error)?),
        );
    }
    g.set_attribute(
        "skinIndex",
        Attribute::U16(BufferAttribute::new(mesh.joints.clone(), 4, false).map_err(error)?),
    );
    g.set_index(Some(mesh.indices.clone()));
    g.compute_bounding_sphere().map_err(error)?;
    Ok(Arc::new(g))
}

/// One creature's meshes, shared by every one of it on the screen.
pub(super) struct Model {
    pub creature: Creature,
    /// The hide, the horn and the eyes.
    parts: [Arc<BufferGeometry>; 3],
    /// How long its fur is (m).
    fur: f32,
}

#[derive(Default)]
pub(super) struct Models(HashMap<(Kind, u32), Rc<Model>>);

impl Models {
    pub fn get(&mut self, kind: Kind, seed: u32) -> Result<Rc<Model>, String> {
        let key = (kind, seed % VARIANTS);
        if let Some(model) = self.0.get(&key) {
            return Ok(Rc::clone(model));
        }
        let creature = Creature::new(kind, key.1);
        let model = Rc::new(Model {
            fur: creature.form.size
                * (0.7 + 0.5 * creature.coat.grain)
                * match kind {
                    Kind::Stalker => 0.03,
                    Kind::Mauler => 0.042,
                },
            parts: [
                geometry(&creature.hide)?,
                geometry(&creature.hard)?,
                geometry(&creature.eyes)?,
            ],
            creature,
        });
        self.0.insert(key, Rc::clone(&model));
        Ok(model)
    }
}

/// A creature in the scene.
pub(super) struct Beast {
    pub mount: Object3D,
    pub model: Rc<Model>,
    bones: [Object3D; BONES],
    /// The hide, the horn, the eyes and the fur.
    meshes: [Object3D; 4],
    phase: f32,
}

impl Beast {
    pub fn spawn(
        scene: &mut Scene,
        parent: Object3D,
        model: Rc<Model>,
        material: &Arc<Material>,
    ) -> Result<Self, String> {
        let mount = scene.insert(NodeKind::Group);
        scene.add(parent, mount).map_err(error)?;
        let rest = model.creature.form.rest;
        let mut bones = [mount; BONES];
        for (bone, at) in bones.iter_mut().zip(rest) {
            *bone = scene.insert(NodeKind::Group);
            scene.add(mount, *bone).map_err(error)?;
            scene.get_mut(*bone).map_err(error)?.position = vector(at);
        }
        let skin = Skin {
            joints: bones.to_vec(),
            inverse_bind_matrices: rest
                .iter()
                .map(|&at| Matrix4::from_translation(-vector(at)))
                .collect(),
        };
        let coat = model.creature.coat;
        let glow = model.creature.glow;
        let mut meshes = [mount; 4];
        // The fur is the hide again.
        let parts = model.parts.iter().chain([&model.parts[0]]);
        for (kind, (slot, part)) in meshes.iter_mut().zip(parts).enumerate() {
            let fur = kind == 3;
            let mut material = Arc::clone(material);
            let properties = Arc::make_mut(&mut material).properties_mut();
            if fur {
                properties.alpha_test = 0.5;
            }
            let uniforms = &mut properties.vertex_uniforms;
            uniforms[5] = [model.fur, SHELLS as f32, 0., 0.];
            uniforms[0] = [0., 0., 0., kind as f32];
            uniforms[1] = [
                coat.base[0],
                coat.base[1],
                coat.base[2],
                coat.pattern as f32,
            ];
            uniforms[2] = [coat.belly[0], coat.belly[1], coat.belly[2], coat.grain];
            uniforms[3] = [coat.mark[0], coat.mark[1], coat.mark[2], coat.seed];
            uniforms[4] = [glow[0], glow[1], glow[2], coat.nose];
            let node = scene.insert(NodeKind::Mesh(Mesh {
                geometry: Arc::clone(part),
                materials: vec![material],
            }));
            scene.add(mount, node).map_err(error)?;
            let mesh = scene.get_mut(node).map_err(error)?;
            mesh.skin = Some(skin.clone());
            mesh.cast_shadow = kind < 2;
            mesh.receive_shadow = kind != 2;
            if fur {
                mesh.instances = vec![
                    Instance {
                        matrix: Matrix4::IDENTITY,
                        color: Color::WHITE,
                    };
                    SHELLS
                ];
            }
            // Its bounds are those of the rest pose, and it lunges.
            mesh.frustum_culled = false;
            *slot = node;
        }
        Ok(Self {
            mount,
            model,
            bones,
            meshes,
            phase: 0.,
        })
    }

    /// Pose it for this frame. `travel` is how far it moved since the last,
    /// and `distance` how far the eye is from it.
    pub fn update(
        &mut self,
        scene: &mut Scene,
        travel: f32,
        distance: f32,
        mut drive: Drive,
    ) -> Result<(), String> {
        let form = &self.model.creature.form;
        self.phase = (self.phase + travel / form.cycle).fract();
        drive.phase = self.phase;
        for (&bone, (at, turn)) in self.bones.iter().zip(form.pose(&drive)) {
            let node = scene.get_mut(bone).map_err(error)?;
            node.position = vector(at);
            node.quaternion = Quaternion::from_xyzw(
                turn[0].into(),
                turn[1].into(),
                turn[2].into(),
                turn[3].into(),
            );
        }
        let shells = shells(distance);
        for &mesh in &self.meshes {
            let node = scene.get_mut(mesh).map_err(error)?;
            if !node.instances.is_empty() {
                node.instance_count = Some(shells);
            }
            if let NodeKind::Mesh(m) = &mut node.kind {
                let uniforms = &mut Arc::make_mut(&mut m.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                [uniforms[0][0], uniforms[0][1], uniforms[0][2]] =
                    [drive.clock, drive.flash, drive.charge];
                uniforms[5][1] = shells as f32;
            }
        }
        Ok(())
    }
}

fn vector(v: [f32; 3]) -> Vector3 {
    Vector3::new(v[0].into(), v[1].into(), v[2].into())
}
