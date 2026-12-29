//! Load a rigged GLB, play and blend its clips, and mark its meshes for
//! the sun shadow atlas. Parsing lives in [`crate::character`]; this
//! module binds `three-rs-wasm`'s importer, mixer and skinning.

use std::collections::HashMap;
use std::sync::Arc;

use three_rs_wasm::animation::{AnimationMixer, Clip};
use three_rs_wasm::gltf::import_animated;
use three_rs_wasm::material::install_image_codecs;
use three_rs_wasm::math::Quaternion;

use super::{to_three, GpuApp, GpuError, GpuNode, Pose};
use crate::character::{
    glb_buffers, glb_images, inspect_glb, parse_glb, CharacterError, ClipBlend, ShadowSettings,
};

/// Instantiated character: a root group, skinned meshes and a mixer.
pub struct Character {
    root: GpuNode,
    meshes: Vec<GpuNode>,
    clips: Vec<Arc<Clip>>,
    names: Vec<String>,
    mixer: AnimationMixer,
    actions: HashMap<String, usize>,
}

impl Character {
    /// Wrapper group parented into the scene.
    #[must_use]
    pub fn root(&self) -> GpuNode {
        self.root
    }

    /// Mesh nodes, including the skinned body.
    #[must_use]
    pub fn meshes(&self) -> &[GpuNode] {
        &self.meshes
    }

    /// Clip names in file order.
    #[must_use]
    pub fn clip_names(&self) -> &[String] {
        &self.names
    }

    /// Start every clip paused at weight 0, then apply `blend`.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when a clip is missing or the mixer rejects a track.
    pub fn apply_blend(&mut self, blend: &ClipBlend) -> Result<(), GpuError> {
        blend
            .validate_against(&self.names)
            .map_err(|err| GpuError(err.to_string()))?;
        self.ensure_actions()?;
        for action in &mut self.mixer.actions {
            action.weight = 0.0;
            action.enabled = true;
            action.paused = false;
        }
        for (name, weight) in blend.weights() {
            let index = self.actions[name];
            self.mixer.actions[index].weight = *weight;
        }
        Ok(())
    }

    /// Play one clip at full weight.
    ///
    /// # Errors
    ///
    /// See [`Self::apply_blend`].
    pub fn play(&mut self, name: &str) -> Result<(), GpuError> {
        self.apply_blend(&ClipBlend::exclusive(name))
    }

    /// Crossfade two clips. `t = 0` is `from`, `t = 1` is `to`.
    ///
    /// # Errors
    ///
    /// See [`Self::apply_blend`].
    pub fn crossfade(&mut self, from: &str, to: &str, t: f64) -> Result<(), GpuError> {
        let blend = ClipBlend::crossfade(from, to, t).map_err(|err| GpuError(err.to_string()))?;
        self.apply_blend(&blend)
    }

    /// Advance the mixer and write the pose into `gpu`'s scene.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when a track cannot be sampled.
    pub fn update(&mut self, gpu: &mut GpuApp, dt: f64) -> Result<(), GpuError> {
        self.ensure_actions()?;
        self.mixer
            .update(gpu.scene_mut(), dt)
            .map_err(|err| GpuError(err.to_string()))
    }

    fn ensure_actions(&mut self) -> Result<(), GpuError> {
        if !self.actions.is_empty() {
            return Ok(());
        }
        for clip in &self.clips {
            let index = self
                .mixer
                .play(Arc::clone(clip))
                .map_err(|err| GpuError(err.to_string()))?;
            self.mixer.actions[index].weight = 0.0;
            self.actions.insert(clip.name.clone(), index);
        }
        Ok(())
    }
}

impl GpuApp {
    /// Import a rigged GLB, parent it under `parent` and optionally mark
    /// every mesh to cast and receive shadows.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the GLB, image decode or scene insert fails.
    pub fn spawn_character(
        &mut self,
        parent: GpuNode,
        bytes: &[u8],
        pose: Pose,
        shadows: bool,
    ) -> Result<Character, GpuError> {
        inspect_glb(bytes).map_err(|err| GpuError(err.to_string()))?;
        install_image_codecs();
        let gltf = parse_glb(bytes).map_err(|err| GpuError(err.to_string()))?;
        let buffers = glb_buffers(&gltf).map_err(|err| GpuError(err.to_string()))?;
        let images = glb_images(&gltf).map_err(|err| GpuError(err.to_string()))?;
        let animated =
            import_animated(&gltf, &buffers, &images).map_err(|err| GpuError(err.to_string()))?;
        let instance = animated
            .instantiate(self.scene_mut())
            .map_err(|err| GpuError(err.to_string()))?;

        let root = self.insert_group();
        self.add(parent, root)?;
        {
            let node = self
                .scene_mut()
                .get_mut(root)
                .map_err(|err| GpuError(err.to_string()))?;
            node.position = to_three(pose.position);
            node.scale = to_three(pose.scale);
            node.quaternion = Quaternion::from_rotation_y(pose.yaw);
        }
        for &node in &instance.roots {
            self.add(root, node)?;
        }
        for &mesh in &instance.meshes {
            self.set_shadows(mesh, shadows, shadows)?;
        }

        let names = instance
            .clips
            .iter()
            .map(|clip| clip.name.clone())
            .collect::<Vec<_>>();
        Ok(Character {
            root,
            meshes: instance.meshes,
            clips: instance.clips,
            names,
            mixer: AnimationMixer::default(),
            actions: HashMap::new(),
        })
    }

    /// Let the directional sun write the shadow atlas.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when settings are invalid or the sun node is stale.
    pub fn enable_shadows(&mut self, settings: ShadowSettings) -> Result<(), GpuError> {
        let settings = settings
            .validate()
            .map_err(|err: CharacterError| GpuError(err.to_string()))?;
        let sun = self.sun_node();
        let node = self
            .scene_mut()
            .get_mut(sun)
            .map_err(|err| GpuError(err.to_string()))?;
        node.cast_shadow = true;
        node.shadow.map_size = Some(settings.map_size);
        node.shadow.extent = settings.extent;
        node.shadow.bias = settings.bias;
        node.shadow.normal_bias = settings.normal_bias;
        node.shadow.radius = settings.radius;
        node.shadow.far = settings.far;
        Ok(())
    }

    /// Stop the directional sun from writing the shadow atlas.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the sun node is stale.
    pub fn disable_shadows(&mut self) -> Result<(), GpuError> {
        let sun = self.sun_node();
        self.scene_mut()
            .get_mut(sun)
            .map_err(|err| GpuError(err.to_string()))?
            .cast_shadow = false;
        Ok(())
    }

    /// Set whether `node` casts and receives shadows.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn set_shadows(
        &mut self,
        node: GpuNode,
        cast: bool,
        receive: bool,
    ) -> Result<(), GpuError> {
        let object = self
            .scene_mut()
            .get_mut(node)
            .map_err(|err| GpuError(err.to_string()))?;
        object.cast_shadow = cast;
        object.receive_shadow = receive;
        Ok(())
    }
}
