//! Who in the pit is drawn as in the creator (avatar/portrait.rs): the player's own figure
//! always, and with it the others that are closest. Their light is that of the pit.
use super::avatar::portrait::{Portraits, View};
use super::avatar::{scatter, Avatar, Programs};
use super::{clip, Body, Box3, GpuApp, GpuBuffer, HashMap, PitRenderer, Vector3};
use distributed_game_three::render::quality::Tier;
use distributed_game_three::three_rs_wasm::scene::Scene;
use js_sys::Function;
use wasm_bindgen::prelude::wasm_bindgen;

mod crisp;

/// Closer than the first of these, in metres, another figure becomes one. Beyond the second it
/// is none any more. From 9.5 m nobody can tell one from a figure with locks.
const RANGE: [f64; 2] = [10., 12.];

/// What part of its hairs the player's own figure has here, and any other. The creator draws all
/// of them as well when it stands still. With a third one sees the strands of a haircut but not
/// how they lie, and with a fifth the skin between them.
const HAIRS: [f64; 2] = [1., 0.35];

/// It has all of these up to so many metres from the eye. Twice as far away a hair is half as
/// many pixels wide, and half of them do.
const FINE: f64 = 3.;

pub(super) struct Closeups {
    pub programs: Programs,
    portraits: Portraits,
    grow: Option<Function>,
    crisp: Option<crisp::Crisp>,
    /// Where those in the picture stand, the closest first.
    seen: Vec<Vector3>,
}

#[wasm_bindgen]
impl PitRenderer {
    /// A page with workers supplies a function that grows hair in one (avatar/comb.rs).
    /// Without it a figure that comes close takes the time of several frames.
    #[wasm_bindgen(js_name = setHairGrower)]
    pub fn set_hair_grower(&self, grow: Function) {
        if let Some(closeups) = &mut self.inner.borrow_mut().closeups {
            closeups.grow = Some(grow);
        }
    }
}

impl Closeups {
    /// After all lights of the scene. `around` and `buffers` are as for [`Programs::new`].
    pub async fn new(
        gpu: &mut GpuApp,
        around: &str,
        buffers: &[&GpuBuffer],
    ) -> Result<Self, String> {
        let portraits = Portraits::new(gpu, around, buffers, scatter::crowd()).await?;
        let programs = Programs::new(gpu, true, true, around, buffers, Some(&portraits)).await?;
        Ok(Self {
            programs,
            portraits,
            grow: None,
            crisp: crisp::Crisp::new(gpu),
            seen: Vec::new(),
        })
    }

    /// How many figures can be one, the player's own among them. `tier` is the detail right now.
    /// A slow frame lowers it, and then there are fewer others. The player's own figure stays
    /// as it is, unless the player has `chosen` low quality.
    pub fn most(&self, chosen: Tier, tier: u8) -> usize {
        match tier {
            _ if chosen == Tier::Low => 0,
            0 => 1,
            1 => 5,
            _ => self.portraits.room(),
        }
    }

    /// Make the closest figures portraits, `most` of them, and the others like the rest, whose
    /// programs are `common`. Call it before they are dressed.
    pub fn choose(
        &self,
        scene: &mut Scene,
        bodies: &mut HashMap<String, Body>,
        common: &Programs,
        most: usize,
        eye: Vector3,
    ) -> Result<(), String> {
        let mut near = Vec::new();
        for body in bodies.values_mut() {
            let mine = body.appearance.is_some_and(|a| a.mine);
            let Some(avatar) = body.avatar.as_mut() else {
                continue;
            };
            let root = scene.get(body.root).map_err(|e| e.to_string())?;
            let away = eye.distance(root.position);
            let is = avatar.is_portrait();
            // Whoever is one keeps its place for a while.
            let [enter, leave] = RANGE;
            let order = if mine {
                0.
            } else if is {
                away * enter / leave
            } else {
                away
            };
            if avatar.visible && order < enter {
                near.push((order, avatar));
            } else if is {
                avatar.portray(scene, common, None, None)?;
            }
        }
        near.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        // New meshes take time. No more than one figure begins in a frame.
        let mut one = true;
        for (i, (order, avatar)) in near.into_iter().enumerate() {
            let hairs = HAIRS[usize::from(order > 0.)];
            if i >= most {
                avatar.portray(scene, common, None, None)?;
            } else if !avatar.is_portrait() {
                let grown = match &self.grow {
                    Some(grow) => avatar.has_grown(hairs, grow)?,
                    None => true,
                };
                if grown && std::mem::take(&mut one) {
                    let grow = self.grow.as_ref();
                    avatar.portray(scene, &self.programs, Some(hairs), grow)?;
                }
            }
        }
        Ok(())
    }

    /// Call it right before [`Self::present`], as [`Portraits::draw`].
    pub fn draw(
        &mut self,
        gpu: &mut GpuApp,
        bodies: &HashMap<String, Body>,
        camera: &clip::View,
    ) -> Result<(), String> {
        let mut figures: Vec<(f64, Vector3, &Avatar)> = Vec::new();
        let scene = gpu.scene_mut();
        for body in bodies.values() {
            let Some(avatar) = body.avatar.as_ref() else {
                continue;
            };
            if avatar.visible && avatar.is_portrait() {
                let feet = scene.get(body.root).map_err(|e| e.to_string())?.position;
                // Room for a tumble.
                let [min, max] = [-3., 3.].map(|by| feet + Vector3::splat(by));
                if camera.frustum.intersects_box(Box3 { min, max }) {
                    figures.push((camera.eye.distance(feet), feet, avatar));
                } else {
                    avatar.hide_hair(scene)?;
                }
            }
        }
        figures.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
        self.seen = figures.iter().map(|&(_, feet, _)| feet).collect();
        if figures.is_empty() {
            return Ok(());
        }
        let figures: Vec<_> = figures
            .into_iter()
            .map(|(away, _, avatar)| {
                let hairs = avatar.hairs() * (FINE / away).min(1.);
                let eye = camera.eye;
                (avatar, View { eye, hairs })
            })
            .collect();
        self.portraits.draw(gpu, &figures)
    }
    /// Draw the scene and show it. None if there is nothing to add to that.
    pub fn present(&mut self, gpu: &mut GpuApp, camera: &clip::View) -> Option<Result<(), String>> {
        let crisp = self.crisp.as_mut()?;
        if self.seen.is_empty() {
            crisp.shown = false;
            return None;
        }
        Some(crisp.present(gpu, &self.seen, camera))
    }
}
