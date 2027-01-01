//! A validated Vesper scene is immutable. New players need their own joint
//! transforms and animated face, but only the wardrobe pieces they equip.
use super::super::{Attribute, BufferAttribute, BufferGeometry, Matrix4, Mesh, Vector3};
use super::ears::{thickness, THICK};
use super::features::{relief, Features};
use super::{error, patterns, playback, Arc, NodeKind, Object3D, Outfit, Programs, Scene};
use crate::hair::{
    beard::{Follicle, Skin, CORNERS},
    Hair, Ribbons, Scalp, Style,
};
use distributed_game_three::three_rs_wasm::{
    gltf::GltfInstance,
    material::{Material, MeshBasicMaterial},
    scene::Node,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub(super) const SWORD_SOCKET: &str = "Socket_practiceSword";

pub(super) struct Template {
    scene: Scene,
    nodes: Vec<Object3D>,
    meshes: Vec<Object3D>,
    animated: Vec<Object3D>,
    pub playback: playback::Bank,
    pub patterns: patterns::Patterns,
    pub features: Features,
    /// The hair of the last portraits. It is some ten megabytes for a haircut. The ponytail
    /// takes two of these, and a beard one.
    hair: RefCell<[(String, [Arc<BufferGeometry>; 2]); 3]>,
    /// The skin under each hair of the beard among them.
    follicles: RefCell<Vec<Follicle>>,
    /// The face for the lamps of the creator.
    pub lit_face: Arc<BufferGeometry>,
    compact: super::compact::Layout,
}

impl Template {
    pub fn new(
        mut scene: Scene,
        mut instance: GltfInstance,
        model: super::Model,
        features: Features,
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
            follicles: Default::default(),
            lit_face,
            compact: Default::default(),
        }))
    }

    fn mesh(&self, name: &str) -> Result<&Mesh, String> {
        for &id in &self.meshes {
            let node = self.scene.get(id).map_err(error)?;
            if let (true, NodeKind::Mesh(mesh)) = (node.name == name, &node.kind) {
                return Ok(mesh);
            }
        }
        Err(format!("no {name} in the model"))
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
            portrait: false,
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
                _ => return Err("invalid Vesper material".into()),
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

fn floats<const N: usize>(from: &BufferGeometry, name: &str) -> Result<Vec<[f32; N]>, String> {
    let attribute = from
        .get_attribute(name)
        .ok_or_else(|| format!("missing {name} for hair"))?;
    let mut values = vec![[0.; N]; attribute.count()];
    for (i, value) in values.iter_mut().enumerate() {
        for (k, x) in value.iter_mut().enumerate() {
            *x = attribute.get_component(i, k).map_err(error)? as f32;
        }
    }
    Ok(values)
}

/// How one haircut is held, and its triangles. The ponytail goes with the crown of the
/// braid.
fn style(name: &str) -> (Style, usize) {
    match name {
        "Flyaways_1" => (Style::Tied, 150_000),
        "Flyaways_4" => (Style::Tail, 45_000),
        "Flyaways_11" | "Flyaways_13" | "Flyaways_14" => (Style::Tied, 180_000),
        "Flyaways_5" | "Flyaways_15" => (Style::Spikes, 180_000),
        _ => (Style::Cut, 180_000),
    }
}

fn grown(
    ribbons: &BufferGeometry,
    face: &BufferGeometry,
    (style, budget): (Style, usize),
) -> Result<Hair, String> {
    let light: Vec<_> = floats::<1>(ribbons, "color")?.concat();
    let inside: Vec<_> = floats::<2>(face, "uv2")?.iter().map(|uv| uv[1]).collect();
    Ok(Hair::grow(
        &Ribbons {
            position: &floats(ribbons, "position")?,
            normal: &floats(ribbons, "normal")?,
            uv: &floats(ribbons, "uv")?,
            size: &floats(ribbons, "uv1")?,
            curl: &floats(ribbons, "uv2")?,
            light: &light,
        },
        &Scalp {
            position: &floats(face, "position")?,
            normal: &floats(face, "normal")?,
            inside: &inside,
            index: face.get_index().ok_or("the face has no index")?,
        },
        style,
        budget,
    ))
}

/// The beard on a face, and the skin under each hair of it.
fn bearded(face: &BufferGeometry) -> Result<(BufferGeometry, Vec<Follicle>), String> {
    let inside: Vec<_> = floats::<2>(face, "uv2")?.iter().map(|uv| uv[0]).collect();
    let (hair, follicles) = Hair::beard(&Skin {
        position: &floats(face, "position")?,
        normal: &floats(face, "normal")?,
        chart: &floats(face, "uv1")?,
        inside: &inside,
        index: face.get_index().ok_or("the face has no index")?,
    });
    let corners = || follicles.iter().flat_map(|f| [f; CORNERS]);
    let mut geometry = combed(hair)?;
    // A corner of the skin has its own four joints. The closest one speaks for a hair.
    let closest = |(of, shares): &Follicle| {
        let most = (0..3).max_by(|&a, &b| shares[a].total_cmp(&shares[b]));
        of[most.unwrap_or(0)] as usize
    };
    let joints = floats::<4>(face, "skinIndex")?;
    let weights = floats::<4>(face, "skinWeight")?;
    let joints = corners().flat_map(|f| joints[closest(f)].map(|joint| joint as u16));
    let weights = corners().flat_map(|f| weights[closest(f)]);
    let joints = BufferAttribute::new(joints.collect(), 4, false).map_err(error)?;
    let weights = BufferAttribute::new(weights.collect(), 4, false).map_err(error)?;
    geometry.set_attribute("skinIndex", Attribute::U16(joints));
    geometry.set_attribute("skinWeight", Attribute::F32(weights));
    Ok((geometry, follicles))
}

fn combed(hair: Hair) -> Result<BufferGeometry, String> {
    // All of it moves with the head, the only joint that is left.
    let count = hair.position.len() / 3;
    let mut geometry = BufferGeometry::default();
    let joints = BufferAttribute::new(vec![0; 4 * count], 4, false).map_err(error)?;
    let weights = [1_f32, 0., 0., 0.].repeat(count);
    geometry.set_attribute("skinIndex", Attribute::U16(joints));
    for (name, size, values) in [
        ("position", 3, hair.position),
        ("normal", 3, hair.along),
        ("tangent", 4, hair.out),
        ("uv", 2, hair.uv),
        ("uv1", 2, hair.place),
        ("color", 3, hair.tone),
        ("skinWeight", 4, weights),
    ] {
        let values = BufferAttribute::new(values, size, false).map_err(error)?;
        geometry.set_attribute(name, Attribute::F32(values));
    }
    geometry.set_index(Some(hair.index));
    Ok(geometry)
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
            // Both WebGPU views use 4x MSAA. Keep depth writes and let the
            // mask cover individual samples along a strand.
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
    pub portrait: bool,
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

    /// Every hair (src/hair.rs) for the ribbons on the locks. The shader draws these hairs,
    /// and needs no picture of a lock. They are most of the pixels of a portrait, each many
    /// times over: surface.wgsl has a short way to light them, and the engine adds nothing.
    /// Or only what `casts` their shadow.
    pub fn comb(&self, name: &str, casts: bool, mesh: &mut Mesh) -> Result<(), String> {
        let mut last = self.template.hair.borrow_mut();
        let known = last.iter().position(|(comb, _)| comb == name);
        last[..=known.unwrap_or(2)].rotate_right(1);
        if known.is_none() {
            let face = &self.template.mesh("Face")?.geometry;
            let both = if name == "Beard" {
                let (beard, follicles) = bearded(face)?;
                self.template.follicles.replace(follicles);
                [BufferGeometry::default(), beard]
            } else {
                let ribbons = &self.template.mesh(name)?.geometry;
                let hair = grown(ribbons, face, style(name))?;
                [combed(hair.coarse())?, combed(hair)?]
            };
            last[0] = (name.into(), both.map(Arc::new));
        }
        mesh.geometry = last[0].1[usize::from(!casts)].clone();
        let mut properties = mesh.materials[0].properties().clone();
        properties.map = Some(self.program.white.clone());
        properties.alpha_test = 0.11;
        mesh.materials[0] = Arc::new(Material::Basic(MeshBasicMaterial { properties }));
        Ok(())
    }

    /// How far the expression of the face has moved the skin under each hair of a grown
    /// beard, before the joints move it. Nothing without a beard. Keys for every corner of
    /// every hair would take twice the memory of the hairs.
    pub fn whiskers(&self, scene: &Scene) -> Result<Vec<[f32; 4]>, String> {
        let part = |name| {
            let mut shown = self.shown.iter().filter_map(|&id| scene.get(id).ok());
            shown.find(|part| part.name == name)
        };
        let (true, Some(_), Some(face)) = (self.portrait, part("Beard"), part("Face")) else {
            return Ok(Vec::new());
        };
        let skin = &self.template.mesh("Face")?.geometry;
        let mut moved = vec![Vector3::ZERO; skin.vertex_count()];
        let keys = skin.morph_attributes.get("position").into_iter().flatten();
        for (key, &weight) in keys.zip(&face.morph_weights) {
            if weight == 0. {
                continue;
            }
            for (i, sum) in moved.iter_mut().enumerate() {
                *sum += key.vector3(i).map_err(error)? * weight;
            }
        }
        let follicles = self.template.follicles.borrow();
        let under = follicles.iter().map(|(of, shares)| {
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
