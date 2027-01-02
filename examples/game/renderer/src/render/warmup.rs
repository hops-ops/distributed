//! What needs a new shader shows only once that is translated, which can take
//! seconds. On a road out of town several expensive materials first enter the
//! frustum together, a first shot brings its beam and the dust, and a wall
//! opens before the camera. Ask for all these once the first picture is there.
use super::*;
use std::collections::VecDeque;

/// Keep optional shader work off the critical path of the first few steps.
/// Even async pipeline creation needs synchronous shader and layout work.
/// Only warm-up meshes wait here. A real shot or a car can draw immediately.
#[derive(Default)]
pub(super) struct Probes {
    waiting: VecDeque<Object3D>,
    temporary: Vec<Object3D>,
}

impl Probes {
    fn queue(&mut self, gpu: &mut GpuApp, root: Object3D, temporary: bool) -> Result<(), String> {
        let children = gpu
            .scene()
            .get(root)
            .map_err(|e| e.to_string())?
            .children()
            .to_vec();
        for child in children {
            gpu.scene_mut()
                .get_mut(child)
                .map_err(|e| e.to_string())?
                .visible = false;
            self.waiting.push_back(child);
        }
        if temporary {
            self.temporary.push(root);
        }
        Ok(())
    }

    pub(super) fn pending(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub(super) fn advance(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        if let Some(child) = self.waiting.pop_front() {
            gpu.scene_mut()
                .get_mut(child)
                .map_err(|e| e.to_string())?
                .visible = true;
        }
        Ok(())
    }

    // Keep the last probe alive until it has actually been drawn.
    pub(super) fn retire(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        if !self.pending() {
            for group in self.temporary.drain(..) {
                gpu.dispose(group).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

const MIRRORED: Vector3 = Vector3::new(1., 1., -1.);

/// Identical indices guarantee no covered pixels, even if a shader
/// displaces its vertices.
fn triangle() -> Result<BufferGeometry, String> {
    attribute_mesh(vec![0.; 3], vec![0.; 2], vec![0; 3])
}

/// Draw a material under `root`, for as long as that stays.
fn prepare(
    gpu: &mut GpuApp,
    root: Object3D,
    material: &Arc<Material>,
    geometry: &Arc<BufferGeometry>,
    [cast, receive]: [bool; 2],
    scale: Vector3,
) -> Result<(), String> {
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
    node.scale = scale;
    Ok(())
}

/// Zero-area triangles with the same attributes as each live mesh.
struct Layouts {
    card: Arc<BufferGeometry>,
    surface: Arc<BufferGeometry>,
    plant: Arc<BufferGeometry>,
    tree: Arc<BufferGeometry>,
}

fn layouts() -> Result<Layouts, String> {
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
    Ok(Layouts {
        card,
        surface,
        plant,
        tree,
    })
}

impl Inner {
    /// Start translating companion materials, shadows and ability effects once
    /// the world is playable. Drop the probes after use. No species
    /// mesh is built or uploaded until a player actually brings a pet.
    pub(super) fn prepare_companions(&mut self) -> Result<(), String> {
        if self.airfield.is_some() || self.pet_warmup.is_some() {
            return Ok(());
        }
        let Layouts { surface, tree, .. } = layouts()?;
        let gpu = &mut self.gpu;
        let root = gpu.scene_mut().insert(NodeKind::Group);
        for (mat, mesh) in [
            (&self.flock.material, &surface),
            (&self.herd.material, &tree),
        ] {
            let mut shape = (**mesh).clone();
            set_fibre_colors(&mut shape, &[1.; 3])?;
            prepare(gpu, root, mat, &Arc::new(shape), [true; 2], Vector3::ONE)?;
        }
        fauna::Fauna::prepare(gpu.scene_mut(), root, &self.avatar_program)?;
        prepare(
            gpu,
            root,
            &self.pet_signals.material,
            &self.pet_signals.geometry,
            [false; 2],
            Vector3::ZERO,
        )?;
        if let Some(env) = &mut self.environment {
            env.probes.queue(gpu, root, true)
        } else {
            self.pet_warmup = Some(root);
            Ok(())
        }
    }

    /// What a shot brings into the picture: its light, and dust and powder in a
    /// room, whose frame runs the other way along z. It stays there with nothing
    /// to see, as each number of lights that shine takes a pipeline of its own.
    /// And how far a stroke and a slam reach, and the water that they throw up.
    pub(super) fn prepare_shot(&mut self) -> Result<(), String> {
        let bolt = self.particles.bolt(0, 0.);
        let gpu = &mut self.gpu;
        let root = gpu.scene_mut().insert(NodeKind::Group);
        let ribbon = &self.particles.ribbon;
        prepare(gpu, root, &bolt, ribbon, [false; 2], Vector3::ZERO)?;
        // A rocket is over before its first picture would be ready.
        for (kind, shape) in [
            (particles::Kind::Rocket, &self.particles.rocket),
            (particles::Kind::Trail, ribbon),
        ] {
            let look = Arc::new(Material::Basic(self.particles.surface(kind)));
            prepare(gpu, root, &look, shape, [false; 2], Vector3::ZERO)?;
        }
        if let Some(site) = &mut self.training {
            // Practice lighting is fixed. The scope's 1px placeholder and
            // the next main frame suffice, then retire the whole group.
            site.warmup = Some(root);
            let face = Arc::new(mesh_from(vec![0.; 3], vec![0.; 2], vec![0; 3])?);
            for kind in [particles::Kind::Fragments, particles::Kind::Canister] {
                let material = Arc::new(Material::Basic(self.particles.surface(kind)));
                prepare(gpu, root, &material, &face, [false; 2], Vector3::ONE)?;
            }
            for alpha in [OPACITY_STEPS, OPACITY_STEPS / 2] {
                let tracer = self.overlay_material(0, alpha);
                prepare(
                    &mut self.gpu,
                    root,
                    &tracer,
                    &face,
                    [false; 2],
                    Vector3::ONE,
                )?;
            }
            self.arms.prepare_lens(&mut self.gpu, self.camera)?;
        } else if let Some(env) = &mut self.environment {
            let mut plain = mesh_from(vec![0.; 3], vec![0.; 2], vec![0; 3])?;
            let crown = gpu.scene().get(env.water.crowns());
            let NodeKind::Mesh(crown) = &crown.map_err(|e| e.to_string())?.kind else {
                unreachable!("a sheet of water is a mesh");
            };
            let crown = Arc::clone(&crown.materials[0]);
            let shape = Arc::new(plain.clone());
            for look in [&env.stroke, &crown] {
                prepare(gpu, root, look, &shape, [false; 2], Vector3::ONE)?;
            }
            set_colors(&mut plain, vec![1.; 3])?;
            let warning = &env.warning;
            prepare(
                gpu,
                root,
                warning,
                &Arc::new(plain),
                [false; 2],
                Vector3::ONE,
            )?;
            let mut card = triangle()?;
            set_colors(&mut card, vec![1.; 3])?;
            let dust = &env.dust.material;
            prepare(gpu, root, dust, &Arc::new(card), [false, true], MIRRORED)?;
            // A guardian that comes between the player and the camera, too small to see.
            let (open, statue) = (&env.idols[1], &env.guardian(1, 2).shape);
            prepare(gpu, root, open, statue, [false, true], 1e-5 * MIRRORED)?;
            let powder = &env.stones[ruin::POWDER];
            // One face without any size.
            let nothing = crate::architecture::stones::Skin {
                positions: vec![0.; 3],
                normals: vec![0., 1., 0.],
                uv: vec![0.; 2],
                uv1: vec![0.; 2],
                uv2: vec![0.; 2],
                colors: vec![0.; 4],
                indices: vec![0; 3],
            };
            let dressed = ruin::mesh(nothing, &[])?;
            prepare(gpu, root, powder, &dressed, [false, true], MIRRORED)?;
            // Walls, and those that open before the camera.
            for look in [&env.solid, &env.stones[ruin::SOLID]] {
                prepare(gpu, root, look, &dressed, [false, true], MIRRORED)?;
            }
            env.probes.queue(gpu, root, false)?;
        }
        Ok(())
    }
}

impl Environment {
    pub(super) fn prepare_road(
        &mut self,
        gpu: &mut GpuApp,
        avatar: &avatar::Programs,
    ) -> Result<(), String> {
        // Match the layouts and handedness of the actual water, lit
        // foliage, rocks, fire, foam and spray geometry.
        let sheet = Arc::new(triangle()?);
        let Layouts {
            card,
            surface,
            plant,
            tree,
        } = layouts()?;
        let mut rock = (*surface).clone();
        set_stone_colors(&mut rock, &[1.; 3], [0])?;
        let rock = Arc::new(rock);
        let wall = crate::architecture::stones::Skin {
            positions: vec![0.; 3],
            normals: vec![0., 1., 0.],
            uv: vec![0.; 2],
            uv1: vec![0.; 2],
            uv2: vec![0.; 2],
            colors: vec![1.; 4],
            indices: vec![0; 3],
        };
        let wall = ruin::facade_mesh(wall)?;
        let root = gpu.scene_mut().insert(NodeKind::Group);
        gpu.scene_mut()
            .get_mut(root)
            .map_err(|e| e.to_string())?
            .scale = MIRRORED;
        // Mirrored and ordinary Vesper accessories use different front
        // faces, even when double sided. Either can arrive mid-drive.
        let accessory = avatar.accessory();
        for scale in [Vector3::ONE, MIRRORED] {
            prepare(gpu, root, &accessory, &tree, [true; 2], scale)?;
        }
        for (material, geometry, cast, receive) in [
            (&traffic::glazing(&self.traffic), &surface, false, true),
            (&self.water.material, &sheet, false, false),
            (&self.wood.tree, &wall, true, true),
            (&self.fronts[0], &wall, true, true),
            (&self.solid_front, &wall, true, true),
            (&self.cascades.curtain, &surface, false, true),
            (&self.cascades.pool, &surface, false, true),
            (&self.cascades.spray, &card, false, true),
            (&self.cascades.ice, &surface, false, true),
            (&self.finishes.rock(), &rock, false, true),
            (&self.reef.fish, &surface, false, false),
            (&self.fire.material, &plant, false, false),
            (&self.cover.material, &plant, false, true),
        ] {
            prepare(gpu, root, material, geometry, [cast, receive], Vector3::ONE)?;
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
                (self.lantern.air, &card),
                (self.water.drops(), &card),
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
            node.scale = MIRRORED;
        }
        self.road_due = false;
        self.probes.queue(gpu, root, true)
    }
}
