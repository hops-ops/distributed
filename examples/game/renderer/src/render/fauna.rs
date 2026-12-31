//! Animals whose shapes and poses come from the client. It hands over a mesh
//! for each species and level once, and the bones of each animal every frame.
use super::*;
use distributed_game_three::three_rs_wasm::{
    deformation::Skin,
    material::{Filter, Wrapping},
    math::Vector2,
    scene::Scene,
};
pub(super) mod model;
use model::{Mesh as Arrays, Species};

/// A patch of coat that repeats over an animal: its strands as shades of
/// grey, and which way each one tilts the light.
#[derive(Clone)]
pub(super) struct Tiles {
    pigment: Arc<Texture>,
    relief: Arc<Texture>,
}

impl Tiles {
    /// Two square RGBA pictures of one size, neither of them sRGB.
    pub fn new(pigment: &[u8], relief: &[u8]) -> Result<Self, String> {
        let side = model::tile_side(pigment.len(), relief.len())?;
        let tile = |rgba: &[u8]| {
            let mut tile =
                Texture::from_rgba(side, side, rgba.to_vec(), false).map_err(|e| e.to_string())?;
            tile.wrap_s = Wrapping::Repeat;
            tile.wrap_t = Wrapping::Repeat;
            // Rows as they were written, like the picture of a textured model.
            tile.flip_y = false;
            tile.anisotropy = 4;
            tile.min_filter = Some(Filter::Linear);
            tile.mipmap_filter = Some(Filter::Linear);
            Ok::<_, String>(Arc::new(tile))
        };
        Ok(Self {
            pigment: tile(pigment)?,
            relief: tile(relief)?,
        })
    }
}

/// What the `uvs` of a model point into.
pub(super) enum Coat {
    /// The picture of a textured model, which the renderer closes.
    Picture(Texture),
    Tiles(Tiles),
}

pub(super) struct Model {
    geometry: Arc<BufferGeometry>,
    material: Arc<Material>,
    bones: usize,
}

impl Model {
    /// A model with a `coat` has `uvs`, and no other has.
    pub fn new(
        arrays: &Arrays,
        programs: &avatar::Programs,
        coat: Option<Coat>,
    ) -> Result<Self, String> {
        arrays.check()?;
        if coat.is_some() == arrays.uvs.is_empty() {
            return Err("a coat and uvs come together".into());
        }
        let floats = |values: &[f32], each| {
            BufferAttribute::new(values.to_vec(), each, false)
                .map(Attribute::F32)
                .map_err(|e| e.to_string())
        };
        let joints =
            BufferAttribute::new(arrays.joints.to_vec(), 4, false).map_err(|e| e.to_string())?;
        let mut geometry = BufferGeometry::default();
        geometry.set_attribute("position", floats(arrays.positions, 3)?);
        geometry.set_attribute("normal", floats(arrays.normals, 3)?);
        geometry.set_attribute("color", floats(arrays.colors, 3)?);
        geometry.set_attribute("skinIndex", Attribute::U16(joints));
        geometry.set_attribute("skinWeight", floats(arrays.weights, 4)?);
        if coat.is_some() {
            geometry.set_attribute("uv", floats(arrays.uvs, 2)?);
        }
        geometry.set_index(Some(arrays.indices.to_vec()));

        // As the untextured parts of a player. Of their uniforms, the other ones
        // have to stay 0: no fabric ([7].x), hit, water or cutaway ([2].w, [3]).
        let mut material = programs.accessory();
        let look = Arc::make_mut(&mut material);
        if let Material::Standard(m) = look {
            [m.roughness, m.metalness] = [0, 1].map(|i| f64::from(arrays.surface[i]));
        }
        // The dye, which is black at 0.
        look.properties_mut().vertex_uniforms[6] = [1., 1., 1., 0.];
        match coat {
            Some(Coat::Picture(mut picture)) => {
                // As a glTF base colour: the first row of the picture is v = 0.
                picture.flip_y = false;
                picture.anisotropy = 4;
                picture.min_filter = Some(Filter::Linear);
                picture.mipmap_filter = Some(Filter::Linear);
                // The vertex colours shade it.
                look.properties_mut().map = Some(Arc::new(picture));
            }
            Some(Coat::Tiles(tiles)) => {
                // The strands shade the vertex colours around a grey of 211,
                // which animaJS's own material lifts to white.
                look.properties_mut().color = Color(Vector3::splat(255. / 211.));
                look.properties_mut().map = Some(tiles.pigment);
                // The plainer shadings have no relief.
                if let Material::Standard(m) = look {
                    m.normal_map = Some(tiles.relief);
                    m.normal_scale = Vector2::splat(f64::from(arrays.surface[2]));
                }
            }
            None => {}
        }
        Ok(Self {
            geometry: Arc::new(programs.layout(geometry)?),
            material,
            bones: arrays.bones as usize,
        })
    }
}

/// A node of its own beside the rooms, so none of them takes it along.
struct Animal {
    species: String,
    mesh: Object3D,
    joints: Vec<Object3D>,
}

impl Animal {
    fn new(scene: &mut Scene, species: &str) -> Result<Self, String> {
        // It becomes a mesh with the first pose.
        let mesh = scene.insert(NodeKind::Group);
        let node = scene.get_mut(mesh).map_err(|e| e.to_string())?;
        node.name = format!("Animal: {species}");
        node.visible = false;
        // The bounds of a skin take a pass over all its vertices.
        node.frustum_culled = false;
        Ok(Self {
            species: species.into(),
            mesh,
            joints: Vec::new(),
        })
    }

    fn show(&mut self, scene: &mut Scene, model: &Model, palette: &[f32]) -> Result<(), String> {
        let matrices = model::matrices(palette, model.bones)?;
        for extra in self.joints.drain(model.bones.min(self.joints.len())..) {
            scene.dispose(extra).map_err(|e| e.to_string())?;
        }
        while self.joints.len() < model.bones {
            let joint = scene.insert(NodeKind::Group);
            scene.add(self.mesh, joint).map_err(|e| e.to_string())?;
            let node = scene.get_mut(joint).map_err(|e| e.to_string())?;
            // Their world matrices are the palette, and stay as they are set.
            node.matrix_auto_update = false;
            node.matrix_world_auto_update = false;
            self.joints.push(joint);
        }
        for (&joint, matrix) in self.joints.iter().zip(matrices) {
            let node = scene.get_mut(joint).map_err(|e| e.to_string())?;
            node.matrix_world = matrix;
        }
        let node = scene.get_mut(self.mesh).map_err(|e| e.to_string())?;
        node.visible = true;
        if matches!(&node.kind, NodeKind::Mesh(m) if Arc::ptr_eq(&m.geometry, &model.geometry)) {
            return Ok(());
        }
        // The buffers of a geometry are shared and stay on the GPU with it.
        let shadow = model.material.properties().shadow_program.is_some();
        node.cast_shadow = shadow;
        node.receive_shadow = shadow;
        node.kind = NodeKind::Mesh(Mesh::new(
            Arc::clone(&model.geometry),
            Arc::clone(&model.material),
        ));
        node.skin = Some(Skin {
            joints: self.joints.clone(),
            inverse_bind_matrices: vec![Matrix4::IDENTITY; model.bones],
        });
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Fauna {
    pub models: Species<Model>,
    /// By the name the client gave each kind of coat.
    pub coats: HashMap<String, Tiles>,
    animals: HashMap<u32, Animal>,
    last: u32,
}

impl Fauna {
    pub fn spawn(&mut self, scene: &mut Scene, species: &str) -> Result<u32, String> {
        let animal = Animal::new(scene, species)?;
        self.last += 1;
        self.animals.insert(self.last, animal);
        Ok(self.last)
    }

    /// Whether there is something to see of it now.
    pub fn pose(
        &mut self,
        scene: &mut Scene,
        id: u32,
        level: u8,
        palette: &[f32],
    ) -> Result<bool, String> {
        let Some(animal) = self.animals.get_mut(&id) else {
            return Ok(false);
        };
        match self.models.get(&animal.species, level)? {
            Some(model) if !palette.is_empty() => {
                animal.show(scene, model, palette)?;
                Ok(true)
            }
            _ => {
                let node = scene.get_mut(animal.mesh).map_err(|e| e.to_string())?;
                node.visible = false;
                Ok(false)
            }
        }
    }

    pub fn remove(&mut self, scene: &mut Scene, id: u32) {
        if let Some(animal) = self.animals.remove(&id) {
            // Nobody else has its nodes, so they are still there.
            let _ = scene.dispose(animal.mesh);
        }
    }

    pub fn clear(&mut self, scene: &mut Scene) {
        for (_, animal) in self.animals.drain() {
            let _ = scene.dispose(animal.mesh);
        }
    }

    /// Until their next poses. The last ones are from where another room was
    /// the middle of the world.
    pub fn hide(&self, scene: &mut Scene) -> Result<(), String> {
        for animal in self.animals.values() {
            let node = scene.get_mut(animal.mesh).map_err(|e| e.to_string())?;
            node.visible = false;
        }
        Ok(())
    }

    /// Models, animals, how many of those are drawn, and their triangles.
    pub fn stats(&self, scene: &Scene) -> [u32; 4] {
        let drawn = (self.animals.values()).filter_map(|animal| {
            let node = scene.get(animal.mesh).ok()?;
            node.geometry().filter(|_| node.visible)
        });
        let triangles = drawn.map(|g| g.index.as_ref().map_or(0, |i| i.len() / 3));
        let (count, sum) = triangles.fold((0, 0), |(n, sum), t| (n + 1, sum + t));
        [self.models.count(), self.animals.len(), count, sum].map(|n| n as u32)
    }

    /// One bone and one triangle that covers no pixel, with the attributes and
    /// the material of any animal.
    pub fn prepare(
        scene: &mut Scene,
        root: Object3D,
        programs: &avatar::Programs,
    ) -> Result<(), String> {
        let arrays = Arrays {
            bones: 1,
            positions: &[0.; 3],
            normals: &[0., 1., 0.],
            colors: &[1.; 3],
            indices: &[0; 3],
            joints: &[0; 4],
            weights: &[1., 0., 0., 0.],
            surface: &[1., 0., 0.],
            uvs: &[],
        };
        let mut probe = Animal::new(scene, "warm-up")?;
        scene.add(root, probe.mesh).map_err(|e| e.to_string())?;
        let still = Matrix4::IDENTITY.as_mat4().to_cols_array();
        probe.show(scene, &Model::new(&arrays, programs, None)?, &still)
    }
}

impl Inner {
    /// The floor an animal stands on at a point of the focused room, and the
    /// water over it. Ice that carries it is a floor without water.
    pub(super) fn fauna_ground(&self, x: f32, y: f32) -> [f32; 2] {
        // The surveyed ground goes on into the passages.
        let room = (self.focus)
            .filter(|_| x.abs().max(y.abs()) <= HALF)
            .and_then(|(_, rx, ry)| self.rooms.get(&(rx, ry)));
        let Some((room, bed)) =
            room.and_then(|room| Some((room, room.living.support(&room.terrain, x, y)?)))
        else {
            return [f32::NAN; 2];
        };
        let stage = room.stage([x, y]);
        if stage <= bed {
            return [bed, f32::NAN];
        }
        let floor = room.bearing(self.clock.seconds)(x, y);
        [floor, if stage > floor { stage } else { f32::NAN }]
    }
}
