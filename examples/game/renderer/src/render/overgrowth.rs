//! What grows on an old building: ivy on its shaded walls, weeds on its ledges and in its
//! joints. It is drawn in patches, each of them anew when a piece below it is gone.
use super::*;
use distributed_game_world::{
    botany::{creep, creeper_mesh, feet, weeds, weeds_mesh, Joint, Weed},
    masonry::{Building, Cells, Piece, Plan, Touch, V3},
};
use std::collections::BTreeSet;

/// From how far away the leaves of a patch are fewer and larger, and how much closer
/// one has to come for all of them (m).
const FAR: f64 = 6.;
const BACK: f64 = 2.;

#[derive(Default)]
struct Patch {
    /// Its lowest and highest x and y. It is as high as the building.
    area: [[f64; 2]; 2],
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

/// How many creepers grow on something, how many joints each of them has, how well it is
/// kept, and the edge of a patch (m): the less there is in one, the larger they are.
pub(super) type Habit = (usize, usize, f32, f32);

/// The same for a wall between two rooms, in the biomes where something climbs.
pub(super) fn on_wall(biome: u8, key: u32) -> Option<Habit> {
    let part = match biome {
        2 => 60,
        3 => 30,
        _ => 0,
    };
    (key % 100 < part).then_some((1, 400, 0.2, 14.))
}

/// The same for steps and podiums, where nobody has walked for long.
pub(super) const STEPS: Habit = (0, 0, 0.17, 14.);

pub(super) fn habit(what: Building) -> Option<Habit> {
    match what {
        Building::Castle => Some((6, 3000, 0., 4.)),
        Building::Wall => Some((1, 2200, 0., 4.)),
        Building::Workshop => Some((2, 2600, 0.04, 4.)),
        Building::Cottage => Some((1, 2200, 0.12, 4.)),
        // These are looked after, and walls between rooms and steps have their own.
        Building::House(_)
        | Building::Shop
        | Building::Temple
        | Building::Village(_)
        | Building::Fence(_)
        | Building::Gate(_)
        | Building::Steps(_) => None,
    }
}

impl Overgrowth {
    /// Something grows on a building, the first of whose seats has this number among
    /// all in the room.
    pub fn grow(
        &mut self,
        (count, joints, kept, edge): Habit,
        plan: &Plan,
        first: u16,
        key: u32,
        ground: impl Fn(f32, f32) -> f32,
    ) {
        let touch = Touch::new(plan);
        let feet = feet(&touch, &ground, key);
        let feet = feet.iter().zip(key..).take(count);
        let before = self.creepers.len();
        self.creepers.extend(feet.map(|(foot, key)| {
            let mut joints = creep(&touch, foot, &ground, key, joints);
            joints.iter_mut().for_each(|joint| joint.seat += first);
            joints
        }));
        let mut patches: BTreeMap<[i32; 2], Patch> = BTreeMap::new();
        let place = |[x, y, _]: V3| [x, y].map(|v| (v / edge).floor() as i32);
        for (creeper, joints) in self.creepers.iter().enumerate().skip(before) {
            for (i, joint) in joints.iter().enumerate() {
                let patch = patches.entry(place(joint.at)).or_default();
                patch.joints.entry(creeper).or_default().push(i as u32);
            }
        }
        for mut weed in weeds(&touch, &ground, kept, key) {
            weed.on.seat += first;
            let patch = patches.entry(place(weed.on.at)).or_default();
            patch.weeds.push(weed);
        }
        for (at, patch) in &mut patches {
            patch.area = [0, 1].map(|end| at.map(|v| f64::from(v + end) * f64::from(edge)));
            patch.stale = true;
        }
        self.patches.extend(patches.into_values());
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
            let [lo, hi] = patch.area;
            let beside = |k: usize, v: f64| (lo[k] - v).max(v - hi[k]).max(0.);
            let far = beside(0, eye.x).hypot(beside(1, eye.z)) > range;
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
