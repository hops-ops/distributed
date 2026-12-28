//! Stream underwater plant beds independently of the shore. Each patch
//! keeps its previous draw until its replacement is ready.
use super::*;
use crate::habitat::seabed::{partition, Bed};

struct Patch {
    bed: Bed,
    shown: Option<(Detail, Season)>,
    surface: Option<clip::Surface>,
}

impl Patch {
    fn clear(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        if let Some(old) = self.surface.take() {
            gpu.dispose(old.node).map_err(|e| e.to_string())?;
        }
        self.shown = None;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Beds(Vec<Patch>);

impl Beds {
    pub fn visible(&self) -> bool {
        self.surfaces().next().is_some()
    }

    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        self.0.iter().filter_map(|p| p.surface.as_ref())
    }

    pub fn clear(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        for patch in &mut self.0 {
            patch.clear(gpu)?;
        }
        Ok(())
    }

    pub fn excavate(
        &mut self,
        before: &game_sim::mobpit::earth::Excavation,
        after: &game_sim::mobpit::earth::Excavation,
    ) {
        for patch in &mut self.0 {
            if patch.bed.changed(before, after) {
                patch.shown = None;
            }
        }
    }

    pub fn survey(&mut self, gpu: &mut GpuApp, roots: &mut Vec<Root>) -> Result<(), String> {
        let beds = partition(roots);
        if self.0.iter().map(|p| &p.bed).eq(&beds) {
            return Ok(());
        }
        // An edited planting should not turn a full seabed into bare sand
        // while the first replacement is still waiting for an upload.
        let mut old = std::mem::take(&mut self.0);
        for bed in beds {
            let previous = old
                .iter()
                .position(|p| p.bed.slot == bed.slot)
                .map(|i| old.swap_remove(i));
            let shown = previous
                .as_ref()
                .filter(|p| p.bed == bed)
                .and_then(|p| p.shown);
            let surface = previous.and_then(|p| p.surface);
            self.0.push(Patch {
                bed,
                shown,
                surface,
            });
        }
        for mut removed in old {
            removed.clear(gpu)?;
        }
        Ok(())
    }
}

struct Change<'a> {
    priority: (f32, i32, i32, usize),
    parent: Object3D,
    patch: &'a mut Patch,
    detail: Detail,
    season: Season,
    cuts: &'a game_sim::mobpit::earth::Excavation,
}

impl Change<'_> {
    fn apply(self, gpu: &mut GpuApp, plants: &Vegetation) -> Result<(), String> {
        let batch = self
            .patch
            .bed
            .surviving(self.detail, self.season, self.cuts);
        let next = if batch.indices.is_empty() {
            None
        } else {
            let geometry = foreground::geometry(batch, &Default::default())?;
            Some(foreground::spawn(gpu, self.parent, geometry, plants)?)
        };
        self.patch.clear(gpu)?;
        self.patch.surface = next;
        self.patch.shown = Some((self.detail, self.season));
        Ok(())
    }
}

/// Spend the next spare upload on the closest patch across *all* resident
/// rooms. Camera changes never leave stale work in a queue. Fill the initial
/// view immediately, before the player is told the scene is ready.
pub(super) fn advance(
    gpu: &mut GpuApp,
    rooms: &mut HashMap<(i32, i32), RoomChunk>,
    plants: &Vegetation,
    (eye, player): (Vector3, Vector3),
    budget: &mut StreamBudget,
) -> Result<(), String> {
    if budget.busy && !budget.cold {
        return Ok(());
    }
    let mut next: Option<Change<'_>> = None;
    for (&(x, y), room) in rooms {
        let Some((_, season, _)) = room.foliage else {
            continue;
        };
        if room.beds.0.is_empty() {
            continue;
        }
        let root = gpu
            .scene()
            .get(room.root)
            .map_err(|e| e.to_string())?
            .position;
        let ground = |v: Vector3| [(v.x - root.x) as f32, (root.z - v.z) as f32];
        let (eye, player) = (ground(eye), ground(player));
        for (i, patch) in room.beds.0.iter_mut().enumerate() {
            let distance = patch.bed.distance(eye, player);
            let detail = Bed::detail(distance, patch.shown.map(|(d, _)| d));
            if patch.shown == Some((detail, season)) {
                continue;
            }
            let change = Change {
                priority: (distance, x, y, i),
                parent: room.root,
                patch,
                detail,
                season,
                cuts: &room.cuts,
            };
            if budget.cold {
                change.apply(gpu, plants)?;
            } else if next.as_ref().is_none_or(|n| change.priority < n.priority) {
                next = Some(change);
            }
        }
    }
    if let Some(change) = next {
        budget.busy = true;
        change.apply(gpu, plants)?;
    }
    Ok(())
}
