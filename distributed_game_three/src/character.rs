//! Rigged-character helpers that compile on the host: GLB inspection,
//! clip blending and shadow-map settings. The wasm32 [`crate::gpu`]
//! backend loads the same bytes through `three-rs-wasm`.

/// Khronos Fox sample used by the shared demos. Attribution is in
/// [`FOX_ATTRIBUTION`].
pub const FOX_GLB: &[u8] = include_bytes!("../assets/fox.glb");

/// Scale that brings the Fox mesh from its authored units to metres.
pub const FOX_METRE_SCALE: f64 = 0.02;

/// Licence notice that must travel with [`FOX_GLB`].
pub const FOX_ATTRIBUTION: &str = "Fox model: PixelMannen (CC0). Rigging and animation: tomkranis (CC BY 4.0). glTF conversion: AsoboStudio and scurest (CC BY 4.0).";

/// Why a character asset or blend was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum CharacterError {
    /// Bytes were not a GLB, or the JSON chunk was unreadable.
    Glb(String),
    /// Clip name was empty, duplicated or missing from a blend.
    Clip(String),
    /// A weight or fade duration was not a finite non-negative number.
    Blend(String),
    /// Shadow map size, extent or bias was out of range.
    Shadow(String),
}

impl std::fmt::Display for CharacterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Glb(msg) | Self::Clip(msg) | Self::Blend(msg) | Self::Shadow(msg) => {
                f.write_str(msg)
            }
        }
    }
}

impl std::error::Error for CharacterError {}

/// What a host build can read from a GLB without a GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterInfo {
    /// Animation clip names, in file order. Unnamed clips are empty strings.
    pub clips: Vec<String>,
    /// Number of skins. A rigged character has at least one.
    pub skins: usize,
    /// Number of meshes in the default scene graph.
    pub meshes: usize,
    /// Embedded image count.
    pub images: usize,
}

/// Directional-light shadow atlas settings. Matches `three-rs-wasm`'s
/// `Shadow` fields that games actually tune.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowSettings {
    /// Shadow map edge in texels. Power of two, 256..=4096.
    pub map_size: u32,
    /// Half-width of the directional shadow camera, metres.
    pub extent: f64,
    /// Depth bias in normalised units.
    pub bias: f64,
    /// Receiver offset along the surface normal, metres.
    pub normal_bias: f64,
    /// PCF radius in texels.
    pub radius: f64,
    /// Shadow camera far plane, metres.
    pub far: f64,
}

impl ShadowSettings {
    /// Close character shadows: 2K map, 16 m extent, modest bias.
    #[must_use]
    pub const fn character() -> Self {
        Self {
            map_size: 2048,
            extent: 16.0,
            bias: -0.0004,
            normal_bias: 0.02,
            radius: 1.5,
            far: 80.0,
        }
    }

    /// Reject a map the atlas cannot allocate.
    ///
    /// # Errors
    ///
    /// [`CharacterError::Shadow`] when a field is out of range.
    pub fn validate(self) -> Result<Self, CharacterError> {
        if !self.map_size.is_power_of_two() || !(256..=4096).contains(&self.map_size) {
            return Err(CharacterError::Shadow(format!(
                "shadow map size must be a power of two in 256..=4096, got {}",
                self.map_size
            )));
        }
        if !(self.extent.is_finite() && self.extent > 0.0) {
            return Err(CharacterError::Shadow(
                "shadow extent must be a positive finite number".into(),
            ));
        }
        if !(self.far.is_finite() && self.far > 0.0) {
            return Err(CharacterError::Shadow(
                "shadow far plane must be a positive finite number".into(),
            ));
        }
        if !self.bias.is_finite() || !self.normal_bias.is_finite() {
            return Err(CharacterError::Shadow(
                "shadow bias values must be finite".into(),
            ));
        }
        if !(self.radius.is_finite() && self.radius >= 0.0) {
            return Err(CharacterError::Shadow(
                "shadow PCF radius must be a finite non-negative number".into(),
            ));
        }
        Ok(self)
    }
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self::character()
    }
}

/// Weighted clip mix. Weights are independent; the GPU mixer fills any
/// remainder from the rest pose, matching `three-rs-wasm`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipBlend {
    weights: Vec<(String, f64)>,
}

impl ClipBlend {
    /// Play a single clip at full weight.
    #[must_use]
    pub fn exclusive(name: impl Into<String>) -> Self {
        Self {
            weights: vec![(name.into(), 1.0)],
        }
    }

    /// Linear crossfade. `t = 0` is fully `from`, `t = 1` is fully `to`.
    ///
    /// # Errors
    ///
    /// [`CharacterError::Blend`] when `t` is not in `[0, 1]` or a name is empty.
    pub fn crossfade(from: &str, to: &str, t: f64) -> Result<Self, CharacterError> {
        if from.is_empty() || to.is_empty() {
            return Err(CharacterError::Clip(
                "crossfade clip names must be non-empty".into(),
            ));
        }
        if !(t.is_finite() && (0.0..=1.0).contains(&t)) {
            return Err(CharacterError::Blend(format!(
                "crossfade t must be in [0, 1], got {t}"
            )));
        }
        if from == to {
            return Ok(Self::exclusive(from));
        }
        Ok(Self {
            weights: vec![(from.to_owned(), 1.0 - t), (to.to_owned(), t)],
        })
    }

    /// Replace or insert a clip weight.
    ///
    /// # Errors
    ///
    /// [`CharacterError`] when the name is empty or the weight is invalid.
    pub fn set(&mut self, name: impl Into<String>, weight: f64) -> Result<(), CharacterError> {
        let name = name.into();
        if name.is_empty() {
            return Err(CharacterError::Clip("clip name must be non-empty".into()));
        }
        if !(weight.is_finite() && weight >= 0.0) {
            return Err(CharacterError::Blend(format!(
                "clip weight must be a finite non-negative number, got {weight}"
            )));
        }
        if let Some(slot) = self.weights.iter_mut().find(|(clip, _)| clip == &name) {
            slot.1 = weight;
        } else {
            self.weights.push((name, weight));
        }
        Ok(())
    }

    /// Named weights, including zeros.
    #[must_use]
    pub fn weights(&self) -> &[(String, f64)] {
        &self.weights
    }

    /// Sum of weights. Values above 1 are allowed; the mixer normalises.
    #[must_use]
    pub fn total(&self) -> f64 {
        self.weights.iter().map(|(_, weight)| *weight).sum()
    }

    /// Check every named clip exists in `available`.
    ///
    /// # Errors
    ///
    /// [`CharacterError::Clip`] when a blend names a missing clip.
    pub fn validate_against(&self, available: &[String]) -> Result<(), CharacterError> {
        for (name, weight) in &self.weights {
            if !(weight.is_finite() && *weight >= 0.0) {
                return Err(CharacterError::Blend(format!(
                    "clip weight must be a finite non-negative number, got {weight}"
                )));
            }
            if !available.iter().any(|clip| clip == name) {
                return Err(CharacterError::Clip(format!(
                    "character has no clip named {name}"
                )));
            }
        }
        Ok(())
    }
}

/// Read clip names, skins and mesh counts from a GLB.
///
/// # Errors
///
/// [`CharacterError::Glb`] when the bytes are not a self-contained GLB.
pub fn inspect_glb(bytes: &[u8]) -> Result<CharacterInfo, CharacterError> {
    let gltf = parse_glb(bytes)?;
    Ok(CharacterInfo {
        clips: gltf
            .document
            .animations()
            .map(|animation| animation.name().unwrap_or("").to_owned())
            .collect(),
        skins: gltf.document.skins().count(),
        meshes: gltf.document.meshes().count(),
        images: gltf.document.images().count(),
    })
}

/// Parse a GLB and keep the decoded document plus the BIN chunk.
///
/// # Errors
///
/// [`CharacterError::Glb`] when the bytes are not a self-contained GLB.
pub fn parse_glb(bytes: &[u8]) -> Result<gltf::Gltf, CharacterError> {
    if bytes.len() < 12 || &bytes[..4] != b"glTF" {
        return Err(CharacterError::Glb("character asset is not a GLB".into()));
    }
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|err| CharacterError::Glb(format!("GLB parse failed: {err}")))?;
    if gltf.blob.is_none() {
        return Err(CharacterError::Glb(
            "character GLB is missing its BIN chunk".into(),
        ));
    }
    Ok(gltf)
}

/// Collect each buffer's bytes. GLB stores the payload in `blob`.
///
/// # Errors
///
/// [`CharacterError::Glb`] when a buffer cannot be resolved.
pub fn glb_buffers(gltf: &gltf::Gltf) -> Result<Vec<Vec<u8>>, CharacterError> {
    let blob = gltf
        .blob
        .as_deref()
        .ok_or_else(|| CharacterError::Glb("character GLB is missing its BIN chunk".into()))?;
    gltf.document
        .buffers()
        .map(|buffer| {
            let start = 0;
            let end = buffer.length();
            blob.get(start..end)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| CharacterError::Glb("character GLB buffer is truncated".into()))
        })
        .collect()
}

/// Collect embedded image bytes in document order.
///
/// # Errors
///
/// [`CharacterError::Glb`] when an image is external or truncated.
pub fn glb_images(gltf: &gltf::Gltf) -> Result<Vec<Vec<u8>>, CharacterError> {
    let blob = gltf.blob.as_deref().unwrap_or(&[]);
    gltf.document
        .images()
        .map(|image| match image.source() {
            gltf::image::Source::View { view, .. } => blob
                .get(view.offset()..view.offset().saturating_add(view.length()))
                .map(<[u8]>::to_vec)
                .ok_or_else(|| CharacterError::Glb("character GLB image is truncated".into())),
            gltf::image::Source::Uri { .. } => Err(CharacterError::Glb(
                "character GLB must embed its images".into(),
            )),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fox_glb_lists_survey_walk_and_run() {
        let info = inspect_glb(FOX_GLB).expect("fox is a GLB");
        assert_eq!(info.clips, ["Survey", "Walk", "Run"]);
        assert_eq!(info.skins, 1);
        assert_eq!(info.meshes, 1);
        assert_eq!(info.images, 1);
        assert!(FOX_ATTRIBUTION.contains("CC BY 4.0"));
    }

    #[test]
    fn inspect_rejects_truncated_bytes() {
        let err = inspect_glb(b"glTF").unwrap_err();
        assert!(matches!(err, CharacterError::Glb(_)));
    }

    #[test]
    fn crossfade_splits_weight_between_two_clips() {
        let blend = ClipBlend::crossfade("Walk", "Run", 0.25).unwrap();
        assert_eq!(
            blend.weights(),
            &[("Walk".into(), 0.75), ("Run".into(), 0.25)]
        );
        blend
            .validate_against(&["Survey".into(), "Walk".into(), "Run".into()])
            .unwrap();
    }

    #[test]
    fn crossfade_rejects_t_outside_unit_interval() {
        let err = ClipBlend::crossfade("Walk", "Run", 1.5).unwrap_err();
        assert!(matches!(err, CharacterError::Blend(_)));
    }

    #[test]
    fn blend_rejects_unknown_clip() {
        let blend = ClipBlend::exclusive("Jump");
        let err = blend
            .validate_against(&["Walk".into(), "Run".into()])
            .unwrap_err();
        assert!(matches!(err, CharacterError::Clip(_)));
    }

    #[test]
    fn shadow_settings_reject_non_power_of_two_maps() {
        let settings = ShadowSettings {
            map_size: 1000,
            ..ShadowSettings::character()
        };
        assert!(settings.validate().is_err());
        ShadowSettings::character().validate().unwrap();
    }

    #[test]
    fn fox_glb_exposes_embedded_png() {
        let gltf = parse_glb(FOX_GLB).unwrap();
        let images = glb_images(&gltf).unwrap();
        assert_eq!(images.len(), 1);
        assert!(images[0].starts_with(b"\x89PNG"));
        let buffers = glb_buffers(&gltf).unwrap();
        assert_eq!(buffers.len(), 1);
        assert!(!buffers[0].is_empty());
    }
}
