//! WebGPU can defer a pipeline's native compilation until its first draw.
//! On a road out of town several expensive materials first enter the
//! frustum together. Exercise their real pipelines while the city loads.
use super::*;

impl Environment {
    pub(super) fn prepare_road(
        &mut self,
        gpu: &mut GpuApp,
        avatar: &avatar::Programs,
    ) -> Result<Object3D, String> {
        // Identical indices guarantee no covered pixels, even if a shader
        // displaces its vertices. Match the layouts and handedness of the
        // actual water, lit foliage, rocks, fire, foam and spray geometry.
        let triangle = || attribute_mesh(vec![0.; 3], vec![0.; 2], vec![0; 3]);
        let sheet = Arc::new(triangle()?);
        let mut colored = triangle()?;
        set_colors(&mut colored, vec![1.; 3])?;
        let card = Arc::new(colored.clone());
        colored.set_attribute(
            "normal",
            Attribute::F32(
                BufferAttribute::new(vec![0., 1., 0.], 3, false).map_err(|e| e.to_string())?,
            ),
        );
        let surface = Arc::new(colored);
        let uv = || {
            BufferAttribute::new(vec![0.; 2], 2, false)
                .map(Attribute::F32)
                .map_err(|e| e.to_string())
        };
        let mut plant = (*surface).clone();
        plant.set_attribute("uv1", uv()?);
        let mut tree = plant.clone();
        tree.set_attribute("uv2", uv()?);
        let (plant, tree) = (Arc::new(plant), Arc::new(tree));
        let root = gpu.scene_mut().insert(NodeKind::Group);
        gpu.scene_mut()
            .get_mut(root)
            .map_err(|e| e.to_string())?
            .scale
            .z = -1.;
        let mut prepare = |material: &Arc<Material>,
                           geometry: &Arc<BufferGeometry>,
                           cast,
                           receive,
                           scale_z|
         -> Result<(), String> {
            let mesh = gpu
                .spawn_with_material(
                    root,
                    Arc::clone(geometry),
                    Arc::clone(material),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(mesh).map_err(|e| e.to_string())?;
            node.frustum_culled = false;
            node.cast_shadow = cast;
            node.receive_shadow = receive;
            node.scale.z = scale_z;
            Ok(())
        };
        // Mirrored and ordinary Vesper accessories use different front
        // faces, even when double sided. Either can arrive mid-drive.
        let accessory = avatar.accessory();
        for scale_z in [1., -1.] {
            prepare(&accessory, &tree, true, true, scale_z)?;
        }
        for (material, geometry, cast, receive) in [
            (&traffic::glazing(&self.traffic), &surface, false, true),
            (&self.water.material, &sheet, false, false),
            (&self.wood.tree, &tree, true, true),
            (&self.cascades.rock, &surface, false, true),
            (&self.cascades.curtain, &surface, false, false),
            (&self.cascades.pool, &surface, false, false),
            (&self.dust.material, &card, false, false),
            (&self.cascades.spray, &card, false, false),
            (&self.cascades.ice, &surface, false, false),
            (&self.finishes.rock(), &surface, false, true),
            (&self.reef.fish, &surface, false, false),
            (&self.fire.material, &plant, false, false),
            (&self.cover.material, &plant, false, true),
        ] {
            prepare(material, geometry, cast, receive, 1.)?;
        }
        // Mist, grass, surf and tyre spray already have meshes, hidden
        // until their first use on a drive. Reuse their live
        // bindings without changing visibility or drawing a whole batch.
        for (id, geometry) in self
            .wood
            .air
            .iter()
            .map(|&id| (id, &card))
            .chain([
                (self.water.spray_node(), &card),
                (self.trails.draws[0], &card),
            ])
            .chain(self.surf.batches().map(|id| (id, &sheet)))
            .chain(self.grass.batches.first().map(|&id| (id, &sheet)))
        {
            let source = gpu.scene().get(id).map_err(|e| e.to_string())?;
            let NodeKind::Mesh(mesh) = &source.kind else {
                continue;
            };
            let receive = source.receive_shadow;
            let material = Arc::clone(&mesh.materials[0]);
            let copy = gpu
                .spawn_with_material(root, Arc::clone(geometry), material, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(copy).map_err(|e| e.to_string())?;
            node.frustum_culled = false;
            node.receive_shadow = receive;
            node.scale.z = -1.;
        }
        self.road_prepared = true;
        Ok(root)
    }
}
