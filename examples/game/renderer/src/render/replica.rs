//! The held world mesh is a coarse build from the view-weapon recipe.
//! Geometry is shared, including across the loading and skinned avatars.
use super::{
    attribute_mesh, set_colors, Arc, Attribute, BufferAttribute, BufferGeometry, Material, Mesh,
    NodeKind, Object3D, Quaternion, Vector3,
};
use crate::firearms::{carry::Carry, Detail, Kit, Part};
use distributed_game_three::three_rs_wasm::scene::Scene;

/// A weapon, and whether its rocket is out of the tube.
type Model = (Kit, bool);

#[derive(Default)]
pub(super) struct Rack(Vec<(Model, Arc<BufferGeometry>)>);

impl Rack {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    fn get(&mut self, of: Model) -> Result<Arc<BufferGeometry>, String> {
        if let Some(i) = self.0.iter().position(|(m, _)| *m == of) {
            let entry = self.0.remove(i);
            let model = entry.1.clone();
            self.0.push(entry);
            return Ok(model);
        }
        let (kit, empty) = of;
        let mut shape = kit.build(Detail::Replica);
        if empty {
            let (faces, _) = shape.indices.as_chunks::<3>();
            let rocket = Part::Magazine as u8 as f32;
            let left = faces
                .iter()
                .filter(|f| shape.vertices[f[0] as usize].part != rocket);
            shape.indices = left.flatten().copied().collect();
        }
        let mut positions = Vec::with_capacity(shape.vertices.len() * 3);
        let mut normals = Vec::with_capacity(positions.capacity());
        let mut colors = Vec::with_capacity(positions.capacity());
        let paint = kit.finish().0;
        let trim = kit.finish().1;
        for v in shape.vertices {
            // +X in the armorer's frame is the avatar's right (-X).
            let [x, y, z] = v.position;
            positions.extend([-x * 0.001, y * 0.001, z * 0.001]);
            let [nx, ny, nz] = v.normal;
            normals.extend([-nx, ny, nz]);
            let albedo = match v.finish as u8 {
                1 | 6 => [0.36, 0.37, 0.39],
                2 | 5 | 19 => [0.12, 0.13, 0.14],
                3 => paint,
                4 | 7 => trim,
                8 => [0.59, 0.32, 0.15],
                11 | 12 | 14 | 15 => [0.12, 0.84, 0.85],
                13 | 18 => [0.85, 0.1, 0.08],
                _ => [0.23, 0.25, 0.26],
            };
            colors.extend(albedo.map(|c| c * c * (1. + v.detail[0] * 0.35)));
        }
        for triangle in shape.indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
        let uv = vec![0.; positions.len() / 3 * 2];
        let mut geo = attribute_mesh(positions, uv, shape.indices)?;
        geo.set_attribute(
            "normal",
            Attribute::F32(BufferAttribute::new(normals, 3, false).map_err(|e| e.to_string())?),
        );
        set_colors(&mut geo, colors)?;
        let geo = Arc::new(geo);
        if self.0.len() == 16 {
            self.0.remove(0);
        }
        self.0.push((of, geo.clone()));
        Ok(geo)
    }
}

#[derive(Default)]
pub(super) struct Replica {
    pub carry: Option<Carry>,
    node: Option<(Model, Object3D)>,
}

impl Replica {
    pub fn animate(&mut self, target: Option<Carry>, dt: f64) {
        if let Some(next) = target {
            self.carry.get_or_insert(next).follow(next, dt);
        } else {
            self.carry = None;
        }
    }

    pub fn place(
        &mut self,
        scene: &mut Scene,
        rack: &mut Rack,
        parent: Object3D,
        yaw: f64,
        material: &Arc<Material>,
        detailed: bool,
    ) -> Result<(), String> {
        if self
            .node
            .is_some_and(|(model, _)| Some(model) != self.carry.map(|c| (c.kit, c.empty())))
        {
            if let Some((_, handle)) = self.node.take() {
                scene.dispose(handle).map_err(|e| e.to_string())?;
            }
        }
        let Some(carry) = self.carry else {
            return Ok(());
        };
        let id = if let Some((_, id)) = self.node {
            id
        } else {
            let model = (carry.kit, carry.empty());
            let mesh = Mesh::new(rack.get(model)?, material.clone());
            let id = scene.insert(NodeKind::Mesh(mesh));
            scene.add(parent, id).map_err(|e| e.to_string())?;
            self.node = Some((model, id));
            id
        };
        let facing = Quaternion::from_rotation_y(yaw + std::f64::consts::FRAC_PI_2);
        let (p, q) = carry.transform();
        let node = scene.get_mut(id).map_err(|e| e.to_string())?;
        node.cast_shadow = detailed;
        node.receive_shadow = detailed;
        node.position = facing * Vector3::from_array(p.to_array());
        node.quaternion = facing * q;
        node.matrix_world_needs_update = true;
        Ok(())
    }
}
