//! A validated Vesper scene is immutable. New players need their own joint
//! transforms and animated face, but only the wardrobe pieces they equip.
use super::super::{Attribute, Matrix4, Vector3};
use super::ears::{thickness, THICK};
use super::{error, patterns, playback, Arc, NodeKind, Object3D, Outfit, Programs, Scene};
use distributed_game_three::three_rs_wasm::{
    attribute::BufferAttribute, gltf::GltfInstance, scene::Node,
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(super) struct Template {
    scene: Scene,
    nodes: Vec<Object3D>,
    meshes: Vec<Object3D>,
    animated: Vec<Object3D>,
    pub playback: playback::Bank,
    pub patterns: patterns::Patterns,
    compact: super::compact::Layout,
}

impl Template {
    pub fn new(mut scene: Scene, instance: GltfInstance) -> Result<Rc<Self>, String> {
        let mut required: HashSet<_> = instance
            .clips
            .iter()
            .flat_map(|clip| clip.tracks.iter().map(|track| track.target))
            .collect();
        for &id in &instance.meshes {
            let part = scene.get_mut(id).map_err(error)?;
            compact_skin(part)?;
            if part.name == "Face" {
                carry_shape(part)?;
            }
            if part.name == "Windswept" {
                carry_rest(part)?;
            }
            if let Some(skin) = &part.skin {
                required.extend(&skin.joints);
            }
        }
        let animated = instance
            .meshes
            .iter()
            .copied()
            .filter(|id| required.contains(id))
            .collect();
        let mut nodes = Vec::new();
        for id in instance.nodes {
            let node = scene.get(id).map_err(error)?;
            // The importer puts each standalone garment under a separate
            // identity group. Keep every transformed, joint or tracked group.
            if node.parent().is_none()
                && node.matrix == Matrix4::IDENTITY
                && !required.contains(&id)
                && matches!(node.children(), [child] if matches!(scene.get(*child).map_err(error)?.kind, NodeKind::Mesh(_)))
            {
                continue;
            }
            nodes.push(id);
        }
        let playback = playback::Bank::new(&scene, &nodes, instance.clips)?;
        Ok(Rc::new(Self {
            scene,
            nodes,
            meshes: instance.meshes,
            animated,
            playback,
            patterns: Default::default(),
            compact: Default::default(),
        }))
    }

    pub fn bind(
        self: &Rc<Self>,
        scene: &mut Scene,
        model: Object3D,
        program: &Programs,
        shadows: bool,
    ) -> Result<(Wardrobe, Vec<Object3D>), String> {
        let mut bound = HashMap::with_capacity(self.nodes.len() + self.animated.len());
        let mut nodes = Vec::with_capacity(self.nodes.len());
        for &source in &self.nodes {
            let id = scene.insert_node(self.scene.get(source).map_err(error)?.clone());
            bound.insert(source, id);
            nodes.push(id);
        }
        for (&source, &id) in self.nodes.iter().zip(&nodes) {
            let parent = self.scene.get(source).map_err(error)?.parent();
            scene
                .add(parent.map_or(model, |p| bound[&p]), id)
                .map_err(error)?;
        }
        let mut wardrobe = Wardrobe {
            template: self.clone(),
            model,
            bound,
            program: program.clone(),
            shadows,
            shown: Vec::new(),
        };
        for &source in &self.animated {
            wardrobe.part(scene, source)?;
        }
        Ok((wardrobe, nodes))
    }
}

/// What surface.wgsl needs to know of a face goes where its color has no alpha. The
/// chart has two of the three rest coordinates of a pore: here is the third, metres in
/// front of the spine, and one more, so that no alpha test throws it away. The thin parts
/// of an ear are from 2, where they are `THICK`, to 3, where nothing would be left.
fn carry_shape(face: &mut Node) -> Result<(), String> {
    let NodeKind::Mesh(mesh) = &mut face.kind else {
        return Err("invalid Vesper face".into());
    };
    let geometry = Arc::make_mut(&mut mesh.geometry);
    let color = geometry
        .get_attribute("color")
        .ok_or("missing Vesper face color")?;
    let normal = geometry
        .get_attribute("normal")
        .ok_or("missing Vesper face normals")?;
    let points = geometry.positions().map_err(error)?;
    // The ears are more than 6 cm from the middle. Only what is there is in their way.
    let sides: Vec<[Vector3; 3]> = geometry
        .get_index()
        .ok_or("missing Vesper face triangles")?
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| points[i as usize]))
        .filter(|t| t.iter().any(|p| p.x.abs() > 0.06))
        .collect();
    let mut values = Vec::with_capacity(points.len() * 4);
    for (i, &p) in points.iter().enumerate() {
        let paint = color.vector3(i).map_err(error)?.as_vec3();
        let mut shape = 1. + p.z;
        if p.x.abs() > 0.06 {
            let inward = -normal.vector3(i).map_err(error)?;
            let thick = thickness(p, inward, &sides);
            if thick < THICK {
                shape = 3. - thick / THICK;
            }
        }
        values.extend(paint.extend(shape as f32).to_array());
    }
    let color = BufferAttribute::new(values, 4, false).map_err(error)?;
    geometry.set_attribute("color", Attribute::F32(color));
    Ok(())
}

/// A photographed haircut is found by where each vertex is at rest, as garments are
/// (cloth.wgsl). The file has that once already.
fn carry_rest(hair: &mut Node) -> Result<(), String> {
    let NodeKind::Mesh(mesh) = &mut hair.kind else {
        return Err("invalid Vesper hair".into());
    };
    let geometry = Arc::make_mut(&mut mesh.geometry);
    let points = geometry.positions().map_err(error)?;
    let (mut side, mut front) = (Vec::new(), Vec::new());
    for p in points {
        side.extend([p.x as f32, p.y as f32]);
        front.extend([p.z as f32, 0.]);
    }
    for (name, values) in [("uv1", side), ("uv2", front)] {
        let values = BufferAttribute::new(values, 2, false).map_err(error)?;
        geometry.set_attribute(name, Attribute::F32(values));
    }
    Ok(())
}

/// A shoe or earring uses a fraction of the full rig. Keep the four joint
/// indices per vertex in the same order, but upload only referenced matrices.
fn compact_skin(part: &mut Node) -> Result<(), String> {
    let (Some(skin), NodeKind::Mesh(mesh)) = (&mut part.skin, &mut part.kind) else {
        return Ok(());
    };
    if skin.joints.len() != skin.inverse_bind_matrices.len() {
        return Err("invalid Vesper bind matrices".into());
    }
    let geometry = Arc::make_mut(&mut mesh.geometry);
    let Some(Attribute::U16(indices)) = geometry.attributes.get_mut("skinIndex") else {
        return Err("missing Vesper skin indices".into());
    };
    let mut used = Vec::new();
    let mut slots = vec![None; skin.joints.len()];
    for index in indices.array_mut() {
        let old = usize::from(*index);
        let slot = slots.get_mut(old).ok_or("invalid Vesper joint")?;
        *index = *slot.get_or_insert_with(|| {
            used.push(old);
            (used.len() - 1) as u16
        });
    }
    skin.joints = used.iter().map(|&i| skin.joints[i]).collect();
    skin.inverse_bind_matrices = used
        .iter()
        .map(|&i| skin.inverse_bind_matrices[i])
        .collect();
    Ok(())
}

pub(super) struct Wardrobe {
    pub template: Rc<Template>,
    model: Object3D,
    bound: HashMap<Object3D, Object3D>,
    program: Programs,
    shadows: bool,
    pub shown: Vec<Object3D>,
}

impl Wardrobe {
    pub fn compact_mesh(
        &self,
        geometry: &mut Arc<super::super::BufferGeometry>,
    ) -> Result<(), String> {
        if self.program.shading != super::Shading::Full {
            *geometry = self.template.compact.shared(geometry)?;
        }
        Ok(())
    }

    pub fn mixer(&self) -> playback::Mixer {
        self.template.playback.bind(&self.bound)
    }

    fn part(&mut self, scene: &mut Scene, source: Object3D) -> Result<Object3D, String> {
        if let Some(&id) = self.bound.get(&source) {
            return Ok(id);
        }
        let mut node = self.template.scene.get(source).map_err(error)?.clone();
        let parent = node
            .parent()
            .and_then(|p| self.bound.get(&p).copied())
            .unwrap_or(self.model);
        if let Some(skin) = &mut node.skin {
            for joint in &mut skin.joints {
                *joint = self.bound[joint];
            }
        }
        node.visible = false;
        // Newly bound skins have no cached pose bounds. Equipping a
        // player enables culling immediately. Residents share the work.
        node.frustum_culled = node.skin.is_none();
        // What is in a face or flat on it does not change the outline of the shadow.
        let flat = [
            "Eyes", "Mouth", "Lash", "Brow", "Hairline", "Roots", "Flyaways",
        ];
        node.cast_shadow = self.shadows && !flat.iter().any(|part| node.name.starts_with(part));
        node.receive_shadow = self.shadows;
        if let NodeKind::Mesh(m) = &mut node.kind {
            let material = Arc::make_mut(&mut m.materials[0]);
            self.program.dress(material);
            let properties = material.properties_mut();
            // Both WebGPU views use 4x MSAA. Keep depth writes and let the
            // mask cover individual samples along a strand.
            if node.name.starts_with("Flyaways_") {
                properties.alpha_to_coverage = true;
                properties.alpha_test = 0.11;
            } else if node.name == "Brows" || node.name.starts_with("Hairline_") {
                properties.alpha_to_coverage = true;
            }
        }
        let id = scene.insert_node(node);
        scene.add(parent, id).map_err(error)?;
        self.bound.insert(source, id);
        Ok(id)
    }

    pub fn equip(&mut self, scene: &mut Scene, outfit: Outfit) -> Result<(), String> {
        for id in self.shown.drain(..) {
            scene.get_mut(id).map_err(error)?.visible = false;
        }
        let template = self.template.clone();
        for &source in &template.meshes {
            if outfit.visible(&template.scene.get(source).map_err(error)?.name) {
                let id = self.part(scene, source)?;
                scene.get_mut(id).map_err(error)?.visible = true;
                self.shown.push(id);
            }
        }
        Ok(())
    }
}
