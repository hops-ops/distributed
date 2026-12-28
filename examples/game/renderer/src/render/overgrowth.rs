//! What grows on an old building: ivy on its shaded walls, weeds on its ledges and in its
//! joints. It is drawn in patches, each of them anew when a piece below it is gone.
use super::*;
use distributed_game_world::{
    botany::{creep, creeper_mesh, feet, weeds, weeds_mesh, Joint, Weed},
    masonry::{Building, Cells, Piece, Plan, Touch, V3},
};
use std::collections::BTreeSet;

/// Edge of a patch, which is as high as the building, from where on its leaves are fewer and larger, and how much closer
/// one has to come for all of them (m).
const EDGE: f32 = 4.;
const FAR: f64 = 8.;
const BACK: f64 = 2.;

#[derive(Default)]
struct Patch {
    middle: [f64; 2],
    /// Which joints of which creeper.
    joints: BTreeMap<usize, Vec<u32>>,
    weeds: Vec<Weed>,
    surface: Option<clip::Surface>,
    far: bool,
    stale: bool,
}

#[derive(Default)]
pub(super) struct Overgrowth {
    creepers: Vec<Vec<Joint>>,
    patches: Vec<Patch>,
    season: Season,
}

impl Overgrowth {
    pub fn new(what: Building, plan: &Plan, key: u32, ground: impl Fn(f32, f32) -> f32) -> Self {
        let (count, joints, kept) = match what {
            Building::Castle => (6, 3000, 0.),
            Building::Wall => (1, 2200, 0.),
            Building::Workshop => (2, 2600, 0.04),
            Building::Cottage => (1, 2200, 0.12),
            // These are looked after.
            Building::House | Building::Shop | Building::Temple | Building::Village(_) => {
                return Self::default()
            }
        };
        let touch = Touch::new(plan);
        let feet = feet(&touch, &ground, key);
        let feet = feet.iter().zip(key..).take(count);
        let creepers: Vec<_> = feet
            .map(|(foot, key)| creep(&touch, foot, &ground, key, joints))
            .collect();
        let mut patches: BTreeMap<[i32; 2], Patch> = BTreeMap::new();
        let place = |[x, y, _]: V3| [x, y].map(|v| (v / EDGE).floor() as i32);
        for (creeper, joints) in creepers.iter().enumerate() {
            for (i, joint) in joints.iter().enumerate() {
                let patch = patches.entry(place(joint.at)).or_default();
                patch.joints.entry(creeper).or_default().push(i as u32);
            }
        }
        for weed in weeds(&touch, &ground, kept, key) {
            let patch = patches.entry(place(weed.on.at)).or_default();
            patch.weeds.push(weed);
        }
        for (at, patch) in &mut patches {
            patch.middle = at.map(|v| (f64::from(v) + 0.5) * f64::from(EDGE));
            patch.stale = true;
        }
        Self {
            creepers,
            patches: patches.into_values().collect(),
            season: Season::default(),
        }
    }

    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        self.patches.iter().filter_map(|p| p.surface.as_ref())
    }

    /// Some seats are not as they were.
    pub fn shake(&mut self, seats: &BTreeSet<usize>) {
        for patch in &mut self.patches {
            patch.stale |= patch.joints.iter().any(|(creeper, joints)| {
                let on = |&i: &u32| usize::from(self.creepers[*creeper][i as usize].seat);
                joints.iter().any(|i| seats.contains(&on(i)))
            });
            let mut weeds = patch.weeds.iter();
            patch.stale |= weeds.any(|w| seats.contains(&usize::from(w.on.seat)));
        }
    }

    /// Draw one patch anew that needs it.
    pub fn mend(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        plants: &Vegetation,
        season: Season,
        standing: &[Piece],
        eye: Vector3,
    ) -> Result<(), String> {
        let turned = std::mem::replace(&mut self.season, season) != season;
        for patch in &mut self.patches {
            patch.stale |= turned && !patch.weeds.is_empty();
            let range = if patch.far { FAR - BACK } else { FAR };
            let [x, z] = patch.middle;
            let far = (x - eye.x).hypot(z - eye.z) > range;
            patch.stale |= far != patch.far;
            patch.far = far;
        }
        let Some(patch) = self.patches.iter_mut().find(|p| p.stale) else {
            return Ok(());
        };
        patch.stale = false;
        if let Some(old) = patch.surface.take() {
            gpu.dispose(old.node).map_err(|e| e.to_string())?;
        }
        let mut left: HashMap<u16, Cells> = HashMap::new();
        for piece in standing {
            let cells = left.entry(piece.seat).or_default();
            piece.cells.iter().for_each(|i| cells.put(i));
        }
        let there = |seat: u16, cell: u8| {
            let cells = left.get(&seat);
            cells.is_some_and(|c| c.has(usize::from(cell)))
        };
        let detail = if patch.far { Detail::Far } else { Detail::Mid };
        let weeds = patch.weeds.iter().filter(|w| there(w.on.seat, w.on.cell));
        let mut mesh = weeds_mesh(weeds, season, detail);
        for (creeper, joints) in &patch.joints {
            mesh.append(creeper_mesh(
                &self.creepers[*creeper],
                joints.iter().copied(),
                true,
                patch.far,
                |joint| there(joint.seat, joint.cell),
            ));
        }
        if !mesh.indices.is_empty() {
            let mesh = foreground::geometry(mesh, &close_plants::Catalogue::default())?;
            patch.surface = Some(foreground::spawn(gpu, parent, mesh, plants)?);
        }
        Ok(())
    }
}
