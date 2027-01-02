//! A validated Vesper scene is immutable. New players need their own joint
//! transforms and animated face, but only the wardrobe pieces they equip.
use super::super::{Attribute, BufferAttribute, BufferGeometry, Matrix4, Mesh, Vector3};
use super::comb::{combed, Comb, Follicles};
use super::ears::{thickness, THICK};
use super::features::{relief, Features};
use super::{error, patterns, playback, Arc, NodeKind, Object3D, Outfit, Programs, Scene};
use crate::hair::Hair;
use distributed_game_three::three_rs_wasm::{
    gltf::GltfInstance,
    material::{Material, MeshBasicMaterial, MeshStandardMaterial},
    scene::Node,
};
use js_sys::Function;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};
use wasm_bindgen_futures::spawn_local;

/// So many triangles of hair are kept for the next who wears it, beside what is worn. The
/// braid, the ponytail and the beard of a figure in the creator have 275,000, and take 25
/// megabytes.
const KEPT: usize = 500_000;

pub(super) const SWORD_SOCKET: &str = "Socket_practiceSword";

pub(super) struct Template {
    scene: Scene,
    nodes: Vec<Object3D>,
    meshes: Vec<Object3D>,
    animated: Vec<Object3D>,
    pub playback: playback::Bank,
    pub patterns: patterns::Patterns,
    pub features: Features,
    /// The hair of the last portraits, the newest first.
    hair: RefCell<Vec<Rc<Comb>>>,
    /// The names of those that a worker grows now.
    growing: RefCell<HashSet<String>>,
    /// The face for a portrait.
    pub lit_face: Arc<BufferGeometry>,
    compact: super::compact::Layout,
}

impl Template {
    pub fn new(
        mut scene: Scene,
        mut instance: GltfInstance,
        model: super::Model,
        mut features: Features,
    ) -> Result<Rc<Self>, String> {
        // All six shield parts are rigidly fitted to the left elbow in
        // the source GLB. Give them a distinct, coincident bind joint under
        // the elbow so pronation follows the full forearm roll without
        // inheriting the wrist's bend. Identity bind keeps every original
        // shield inverse bind matrix unchanged, including the zero-weight
        // secondary indices. No other mesh changes its joint mapping.
        let elbow = instance
            .nodes
            .iter()
            .copied()
            .find(|&id| scene.get(id).is_ok_and(|n| n.name == "left_elbow"))
            .ok_or("missing Vesper left elbow")?;
        let shield_socket = scene.insert(NodeKind::Group);
        scene.get_mut(shield_socket).map_err(error)?.name = crate::twist::SHIELD_TWIST_JOINT.into();
        scene.add(elbow, shield_socket).map_err(error)?;
        instance.nodes.push(shield_socket);
        // The starter sword is also rigidly weighted to one joint. A
        // coincident socket lets practice fit the grip without changing
        // the game sword's authored bind pose or the finger skeleton.
        let hand = instance
            .nodes
            .iter()
            .copied()
            .find(|&id| scene.get(id).is_ok_and(|n| n.name == "right_hand"))
            .ok_or("missing Vesper right hand")?;
        let sword_socket = scene.insert(NodeKind::Group);
        scene.get_mut(sword_socket).map_err(error)?.name = SWORD_SOCKET.into();
        scene.add(hand, sword_socket).map_err(error)?;
        instance.nodes.push(sword_socket);
        let mut required: HashSet<_> = instance
            .clips
            .iter()
            .flat_map(|clip| clip.tracks.iter().map(|track| track.target))
            .collect();
        let mut lit_face = Arc::default();
        for &id in &instance.meshes {
            let part = scene.get_mut(id).map_err(error)?;
            if matches!(model, super::Model::Lyra) {
                crate::shirt_fit::fit_part(part)?;
            }
            compact_skin(part)?;
            if let NodeKind::Mesh(mesh) = &mut part.kind {
                relief(&part.name, &mut mesh.geometry)?;
            }
            if part.name == "Face" {
                lit_face = carry_shape(part)?;
            }
            if let Some(skin) = &mut part.skin {
                if matches!(
                    part.name.as_str(),
                    "Shield_Metal"
                        | "Shield_Leather"
                        | "shield_2_Metal"
                        | "shield_2_Leather"
                        | "shield_3_Metal"
                        | "shield_3_Leather"
                ) {
                    let joint = skin
                        .joints
                        .iter_mut()
                        .find(|j| **j == elbow)
                        .ok_or("shield skin missing left elbow bind")?;
                    *joint = shield_socket;
                }
                if matches!(part.name.as_str(), "Blade_Metal" | "Blade_Leather") {
                    let joint = skin
                        .joints
                        .iter_mut()
                        .find(|j| **j == hand)
                        .ok_or("sword skin missing right hand bind")?;
                    *joint = sword_socket;
                }
                required.extend(&skin.joints);
            }
        }
        for &id in &instance.meshes {
            let part = scene.get_mut(id).map_err(error)?;
            if let NodeKind::Mesh(mesh) = &mut part.kind {
                let keys = features.follow(&part.name, &mut mesh.geometry, &lit_face)?;
                if let Some(keys) = keys {
                    part.morph_weights = vec![0.; keys];
                }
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
            features,
            hair: Default::default(),
            growing: Default::default(),
            lit_face,
            compact: Default::default(),
        }))
    }

    pub fn mesh(&self, name: &str) -> Result<&Mesh, String> {
        for &id in &self.meshes {
            let node = self.scene.get(id).map_err(error)?;
            if let (true, NodeKind::Mesh(mesh)) = (node.name == name, &node.kind) {
                return Ok(mesh);
            }
        }
        Err(format!("no {name} in the model"))
    }

    /// Hairs that have grown already. They are the last that are thrown away from now on.
    fn comb(&self, name: &str, part: f64) -> Option<Rc<Comb>> {
        let mut last = self.hair.borrow_mut();
        let i = last.iter().position(|comb| comb.is(name, part))?;
        last[..=i].rotate_right(1);
        last.first().cloned()
    }

    fn keep(&self, comb: Comb) -> Rc<Comb> {
        let comb = Rc::new(comb);
        let mut last = self.hair.borrow_mut();
        last.insert(0, comb.clone());
        let mut sum = 0;
        last.retain(|comb| {
            sum += comb.hairs.draw_count() / 3;
            sum <= KEPT || Rc::strong_count(comb) > 1
        });
        comb
    }

    /// What they grow from: the ribbons of that name, but for a beard, and the face.
    #[expect(clippy::type_complexity, reason = "two geometries, for `Comb` alone")]
    fn seed(
        &self,
        name: &str,
    ) -> Result<(Option<Arc<BufferGeometry>>, Arc<BufferGeometry>), String> {
        let of = |name| Ok::<_, String>(self.mesh(name)?.geometry.clone());
        let ribbons = (name != "Beard").then(|| of(name)).transpose()?;
        Ok((ribbons, of("Face")?))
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
            portrait: None,
            grow: None,
            combs: Default::default(),
        };
        for &source in &self.animated {
            wardrobe.part(scene, source)?;
        }
        Ok((wardrobe, nodes))
    }

    /// A point in place of each part of the wardrobe, with the same material and the same
    /// attributes: what is drawn with it asks for the same program. There is nothing to see,
    /// and neither the models nor their pictures go to the graphics card for it.
    pub fn swatches(
        &self,
        scene: &mut Scene,
        parent: Object3D,
        program: &Programs,
        shadows: bool,
    ) -> Result<(), String> {
        for &source in &self.meshes {
            let mut node = self.scene.get(source).map_err(error)?.clone();
            program.fit(&mut node, shadows);
            node.skin = None;
            node.morph_weights.clear();
            node.frustum_culled = false;
            let NodeKind::Mesh(mesh) = &mut node.kind else {
                continue;
            };
            let beard = node.name == "Beard";
            if program.portrait && (beard || node.name.starts_with("Flyaways")) {
                mesh.geometry = Arc::new(combed(Hair::default())?);
                program.comb(mesh, beard);
            }
            let mut point = BufferGeometry::default();
            for (name, attribute) in &mesh.geometry.attributes {
                if !name.starts_with("skin") {
                    let size = attribute.item_size();
                    let values = BufferAttribute::new(vec![0.; size], size, false);
                    point.set_attribute(name, Attribute::F32(values.map_err(error)?));
                }
            }
            point.set_index(Some(vec![0; 3]));
            mesh.geometry = Arc::new(point);
            let material = Arc::make_mut(&mut mesh.materials[0]);
            let base = match material {
                Material::Standard(m) => m,
                Material::Physical(m) => &mut m.base,
                _ => &mut MeshStandardMaterial::default(),
            };
            for map in [
                &mut base.properties.map,
                &mut base.normal_map,
                &mut base.occlusion_map,
                &mut base.metallic_roughness_map,
                &mut base.emissive_map,
            ] {
                *map = map.take().map(|_| program.white.clone());
            }
            let id = scene.insert_node(node);
            scene.add(parent, id).map_err(error)?;
        }
        Ok(())
    }
}

/// What surface.wgsl needs to know of a face goes where its color has no alpha. The
/// chart has two of the three rest coordinates of a pore: here is the third, metres in
/// front of the spine, and one more, so that no alpha test throws it away. The thin parts
/// of an ear are from 2, where they are `THICK`, to 3, where nothing would be left.
///
/// The alpha that was there is what red is in the creator, whose lamps do not reach what the
/// sun does (vesper/eyes.mjs). It returns the same face with that shade.
fn carry_shape(face: &mut Node) -> Result<Arc<BufferGeometry>, String> {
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
    let paint: Vec<_> = (0..points.len())
        .map(|i| color.vector3(i))
        .collect::<Result<_, _>>()
        .map_err(error)?;
    // All of a photographed face has one tone, and a dark place has it with too few digits.
    let tone = paint.iter().sum::<Vector3>();
    let tone = tone / tone.x;
    let mut values = Vec::with_capacity(points.len() * 4);
    let mut lit = values.clone();
    for (i, &p) in points.iter().enumerate() {
        let mut shape = 1. + p.z;
        if p.x.abs() > 0.06 {
            let inward = -normal.vector3(i).map_err(error)?;
            let thick = thickness(p, inward, &sides);
            if thick < THICK {
                shape = 3. - thick / THICK;
            }
        }
        let put = |to: &mut Vec<f32>, c: Vector3| {
            to.extend([c.x, c.y, c.z, shape].map(|v| v as f32));
        };
        put(&mut values, paint[i]);
        // Models from before had no alpha.
        let red = match color.item_size() {
            4 => color.get_component(i, 3).map_err(error)?,
            _ => paint[i].x,
        };
        put(&mut lit, tone * red);
    }
    let mut copy = geometry.clone();
    for (geometry, values) in [(geometry, values), (&mut copy, lit)] {
        let color = BufferAttribute::new(values, 4, false).map_err(error)?;
        geometry.set_attribute("color", Attribute::F32(color));
    }
    Ok(Arc::new(copy))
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

impl Programs {
    /// What hairs are drawn with in place of locks.
    /// For hairs. Those of a beard move with the skin under them, and the temporal pass does
    /// not know how (moving.wgsl). It takes the motion of what it finds at the depth of a
    /// pixel. So they leave that of the skin there.
    fn comb(&self, mesh: &mut Mesh, beard: bool) {
        let mut properties = mesh.materials[0].properties().clone();
        properties.map = Some(self.white.clone());
        properties.alpha_test = 0.11;
        properties.depth_write = !beard;
        mesh.materials[0] = Arc::new(Material::Basic(MeshBasicMaterial { properties }));
    }

    /// What a part of the wardrobe is drawn with, and whether it takes part in shadows.
    fn fit(&self, node: &mut Node, shadows: bool) {
        // What is in a face or flat on it does not change the outline of the shadow.
        let flat = [
            "Eyes", "Mouth", "Lash", "Brow", "Hairline", "Roots", "Flyaways",
        ];
        node.cast_shadow = shadows && !flat.iter().any(|part| node.name.starts_with(part));
        node.receive_shadow = shadows;
        if let NodeKind::Mesh(m) = &mut node.kind {
            let material = Arc::make_mut(&mut m.materials[0]);
            self.dress(material);
            let properties = material.properties_mut();
            // With four samples to a pixel the mask covers some of them along a strand. With
            // one it is drawn in some of the frames that the temporal pass adds up
            // (`vesper_covered`). It writes depth either way.
            let kind = crate::wardrobe::surface(&node.name);
            if (4.0..=7.0).contains(&kind) {
                properties.alpha_to_coverage = true;
                if kind <= 5. {
                    properties.alpha_test = 0.11;
                }
            }
        }
    }
}

pub(super) struct Wardrobe {
    pub template: Rc<Template>,
    model: Object3D,
    bound: HashMap<Object3D, Object3D>,
    program: Programs,
    shadows: bool,
    pub shown: Vec<Object3D>,
    /// Hairs in place of locks, and at most what part of them.
    pub portrait: Option<f64>,
    /// What grows them while the figure goes without (`Self::has_grown`). Without it the
    /// figure waits for them.
    pub grow: Option<Function>,
    /// The hairs of a portrait, by their names.
    combs: HashMap<String, Rc<Comb>>,
}

impl Wardrobe {
    /// How much brighter skin is than its picture. The linear .5 of a photograph is the
    /// complexion. shade.wgsl knows that, and the compact program knows no photographs.
    pub fn exposure(&self) -> Result<f64, String> {
        let photographed = match &*self.template.mesh("Face")?.materials[0] {
            Material::Standard(m) => m.emissive_map.is_some(),
            Material::Physical(m) => m.base.emissive_map.is_some(),
            _ => false,
        };
        let compact = self.program.shading == super::Shading::Albedo;
        Ok(if photographed && compact { 2. } else { 1. })
    }

    pub fn compact_mesh(&self, geometry: &mut Arc<BufferGeometry>) -> Result<(), String> {
        if self.program.shading != super::Shading::Full {
            *geometry = self.template.compact.shared(geometry)?;
        }
        Ok(())
    }

    /// Take on other programs, and hairs in place of locks or the other way round. All that
    /// was worn comes off: the next `equip` puts it on again, as it is in the model.
    pub fn change(
        &mut self,
        scene: &mut Scene,
        program: &Programs,
        portrait: Option<f64>,
    ) -> Result<(), String> {
        self.program = program.clone();
        self.portrait = portrait;
        self.shown.clear();
        self.combs.clear();
        let template = self.template.clone();
        for source in &template.meshes {
            if let Some(id) = self.bound.remove(source) {
                scene.dispose(id).map_err(error)?;
            }
        }
        Ok(())
    }

    /// Hairs (src/hair.rs) for the ribbons on the locks. The shader draws them, and needs no
    /// picture of a lock. They are most of the pixels of a portrait, each many times over:
    /// surface.wgsl has a short way to light them, and the engine adds nothing. Or only what
    /// `casts` their shadow.
    pub fn comb(&mut self, name: &str, casts: bool, mesh: &mut Mesh) -> Result<(), String> {
        let part = self.portrait.unwrap_or(1.);
        let comb = match self.template.comb(name, part) {
            Some(comb) => comb,
            None => {
                let (ribbons, face) = self.template.seed(name)?;
                let comb = Comb::new(name, part, ribbons.as_deref(), &face)?;
                self.template.keep(comb)
            }
        };
        mesh.geometry = if casts { &comb.casts } else { &comb.hairs }.clone();
        self.combs.insert(name.into(), comb);
        self.program.comb(mesh, name == "Beard");
        Ok(())
    }

    /// Whether that is hairs, or what casts their shadow, and no lock.
    pub fn is_hair(&self, node: &Node) -> bool {
        self.portrait.is_some()
            && matches!(&node.kind, NodeKind::Mesh(mesh)
                if mesh.materials[0].properties().vertex_uniforms[7][0] == 5.)
    }

    /// Whether there are hairs for all of an outfit, as large a `part` of them. What there is
    /// not yet `grow` makes (`Comb::from_worker`).
    pub fn has_grown(&self, outfit: Outfit, part: f64, grow: &Function) -> Result<bool, String> {
        let mut all = true;
        for &source in &self.template.meshes {
            let name = &self.template.scene.get(source).map_err(error)?.name;
            if name != "Beard" && !name.starts_with("Flyaways_")
                || !outfit.visible(name)
                || self.template.comb(name, part).is_some()
            {
                continue;
            }
            all = false;
            if !self.template.growing.borrow_mut().insert(name.clone()) {
                continue;
            }
            let (ribbons, face) = self.template.seed(name)?;
            let (grow, name) = (grow.clone(), name.clone());
            let template = Rc::downgrade(&self.template);
            spawn_local(async move {
                let seed = (ribbons.clone(), face.clone());
                let comb = Comb::from_worker(grow, name.clone(), part, seed.0, seed.1).await;
                // The player may have left the pit, and then nobody needs it.
                let Some(template) = template.upgrade() else {
                    return;
                };
                let here = || Comb::new(&name, part, ribbons.as_deref(), &face);
                if let Ok(comb) = comb.map_or_else(here, Ok) {
                    template.keep(comb);
                }
                template.growing.borrow_mut().remove(&name);
            });
        }
        Ok(all)
    }

    /// How far the expression of the face has moved the skin under each hair of a grown beard
    /// that is drawn, before the joints move it. Nothing without a beard. Keys for every corner
    /// of every hair would take twice the memory of the hairs.
    pub fn whiskers(&self, scene: &Scene) -> Result<Vec<[f32; 4]>, String> {
        let part = |name| {
            let mut shown = self.shown.iter().filter_map(|&id| scene.get(id).ok());
            shown.find(|part| part.name == name)
        };
        let (Some(comb), Some(beard), Some(face)) =
            (self.combs.get("Beard"), part("Beard"), part("Face"))
        else {
            return Ok(Vec::new());
        };
        let drawn = beard.draw_range.and_then(|range| range.count);
        let skin = &self.template.mesh("Face")?.geometry;
        let Follicles { corners, hairs } = &comb.follicles;
        let mut moved = vec![Vector3::ZERO; corners.len()];
        let keys = skin.morph_attributes.get("position").into_iter().flatten();
        for (key, &weight) in keys.zip(&face.morph_weights) {
            if weight == 0. {
                continue;
            }
            for (&corner, sum) in corners.iter().zip(&mut moved) {
                *sum += key.vector3(corner as usize).map_err(error)? * weight;
            }
        }
        // Two triangles for each.
        let drawn = drawn.map_or(hairs.len(), |count| count.div_ceil(6));
        let under = hairs.iter().take(drawn).map(|(of, shares)| {
            let parts = of.iter().zip(shares);
            let sum: Vector3 = parts
                .map(|(&i, &share)| moved[i as usize] * f64::from(share))
                .sum();
            sum.as_vec3().extend(0.).to_array()
        });
        Ok(under.collect())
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
        self.program.fit(&mut node, self.shadows);
        let id = scene.insert_node(node);
        scene.add(parent, id).map_err(error)?;
        self.bound.insert(source, id);
        Ok(id)
    }

    pub fn equip(&mut self, scene: &mut Scene, outfit: Outfit) -> Result<(), String> {
        self.combs.clear();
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
