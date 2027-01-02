//! What all figures that are portraits share beside their programs: the light inside their
//! skin, and how far that has moved under the hairs of a beard. The creator has one such
//! figure, and the pit has those that are close to the eye.
use super::super::{BufferAccess, GpuApp, GpuBuffer, Vector3};
use super::scatter::{Scatter, Tile};
use super::{error, Avatar};
use crate::hair::beard::MOST;

/// Bytes for one hair of a beard.
const HAIR: u64 = 16;

/// How a portrait is seen in one picture.
pub struct View {
    /// In the world, as the camera of the picture.
    pub eye: Vector3,
    /// What part of its hairs to draw, up to 1. Any part is an even one (hair.rs).
    pub hairs: f64,
}

/// While a figure moves it has all of its hairs only where a pixel is .22 mm wide. With wider
/// pixels it has fewer: they would only flicker. A still picture can have them all.
pub fn hairs(pixel: f64) -> f64 {
    (0.00022 / pixel).clamp(0.2, 1.)
}

pub struct Portraits {
    pub(super) scatter: Scatter,
    pub(super) whiskers: GpuBuffer,
    tiles: Vec<Tile>,
}

impl Portraits {
    /// As many as there are `tiles`. `around` and `buffers` are those of their programs
    /// (`Programs::new`), which come after this.
    pub async fn new(
        gpu: &mut GpuApp,
        around: &str,
        buffers: &[&GpuBuffer],
        tiles: Vec<Tile>,
    ) -> Result<Self, String> {
        let room = tiles.len() as u64 * MOST as u64 * HAIR;
        let whiskers = GpuBuffer::zeroed(gpu.renderer(), room, BufferAccess::Read);
        Ok(Self {
            whiskers: whiskers.map_err(error)?,
            scatter: Scatter::new(gpu, around, buffers, &tiles).await?,
            tiles,
        })
    }

    /// How many figures can be one.
    pub fn room(&self) -> usize {
        self.tiles.len()
    }

    /// Call it right before each picture, with its camera and its lights in place. The first
    /// figure may have the largest tile. This draws the shadow maps for that picture too,
    /// and leaves `shadow_auto_update` off: the picture need not draw them again.
    pub fn draw(&self, gpu: &mut GpuApp, figures: &[(&Avatar, View)]) -> Result<(), String> {
        let mut skin = Vec::new();
        for (place, ((figure, view), &tile)) in figures.iter().zip(&self.tiles).enumerate() {
            figure.show(gpu.scene_mut(), view, tile, (place * MOST) as f32)?;
            skin.extend(figure.skin(gpu.scene()).into_iter().map(|id| (id, place)));
            let under = figure.whiskers(gpu.scene())?;
            if !under.is_empty() {
                let at = (place * MOST) as u64 * HAIR;
                let bytes = bytemuck::cast_slice(&under);
                let written = self.whiskers.write(gpu.renderer(), at, bytes);
                written.map_err(error)?;
            }
        }
        self.scatter.draw(gpu, &skin)
    }
}
