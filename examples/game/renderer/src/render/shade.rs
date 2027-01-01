//! The sun's shadows close to the eye, in a map of their own next to the one of
//! all that is around (sunlight.wgsl reads both). `Light::Sun` of the engine has
//! two maps as well, but fits them around the whole view. Through a lens this
//! wide its texels are twice as large as these, and far away larger than before.
use super::*;

/// Half of what the map covers, and how far before the eye its middle is.
const EXTENT: f64 = 10.;
const AHEAD: f64 = 7.;
pub(super) const TEXELS: u32 = 2048;
/// Maximum offset from the eye on either light-space axis, including
/// the snap to the nearest shadow texel in `follow`.
pub(super) const REACH: f64 = AHEAD + EXTENT + EXTENT / TEXELS as f64;

/// A light without light: only its shadow counts.
pub(super) struct Shade(Object3D);

impl Shade {
    pub fn new(gpu: &mut GpuApp) -> Result<Self, String> {
        let sun = gpu.scene().get(gpu.sun_node()).map_err(|e| e.to_string())?;
        let mut shadow = sun.shadow;
        shadow.extent = EXTENT;
        shadow.map_size = Some(TEXELS);
        shadow.bias = -0.0002;
        shadow.normal_bias = 0.01;
        let node = gpu.scene_mut().insert(NodeKind::Light(Light::Directional {
            color: Color::BLACK,
            intensity: 0.,
            target: Vector3::ZERO,
        }));
        let light = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        light.cast_shadow = true;
        light.shadow = shadow;
        Ok(Self(node))
    }

    pub fn enabled(&self, gpu: &GpuApp) -> bool {
        gpu.scene().get(self.0).is_ok_and(|light| light.cast_shadow)
    }

    pub fn set_enabled(&self, gpu: &mut GpuApp, enabled: bool) -> Result<(), String> {
        let light = gpu.scene_mut().get_mut(self.0).map_err(|e| e.to_string())?;
        light.cast_shadow = enabled;
        Ok(())
    }

    /// Follows the eye by whole texels, so that no edge of a shadow crawls.
    pub fn follow(&self, gpu: &mut GpuApp, view: &clip::View) -> Result<(), String> {
        let sun = gpu.scene().get(gpu.sun_node()).map_err(|e| e.to_string())?;
        let (from, up) = (sun.position, sun.up);
        let ray = -from.normalize();
        let right = ray.cross(up).normalize();
        let texel = 2. * EXTENT / f64::from(TEXELS);
        let ahead = view.projection.row(3).truncate();
        let mut target = view.eye + AHEAD * ahead;
        for side in [right, right.cross(ray)] {
            let at = target.dot(side);
            target += side * ((at / texel).round() * texel - at);
        }
        let light = gpu.scene_mut().get_mut(self.0).map_err(|e| e.to_string())?;
        light.position = target + from;
        light.kind = NodeKind::Light(Light::Directional {
            color: Color::BLACK,
            intensity: 0.,
            target,
        });
        Ok(())
    }
}
