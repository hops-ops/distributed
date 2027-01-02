//! What stands in a quarter of a room: many small meshes for those who are near,
//! of which only those that change are made anew, and one for all who are far
//! away. A frame has time for one part.
use super::*;
use std::sync::Weak;

struct Part {
    places: Vec<stones::Place>,
    area: Area,
    range: Range,
    surface: Option<clip::Surface>,
    /// One per Range. The section owns the lookup, never the retention.
    meshes: [Weak<BufferGeometry>; 3],
    stale: bool,
    /// What the whole quarter has of it, and whether it changed since.
    flat: Option<Skin>,
    old: bool,
}

pub(super) struct Quarter {
    parts: Vec<Part>,
    area: Area,
    /// Whether light goes through it. That is drawn apart from the rest.
    clear: bool,
    /// Whether players built it.
    added: bool,
    range: Range,
    /// All of it for those who are far away, and whether that has to be put
    /// together anew.
    whole: Option<clip::Surface>,
    stale: bool,
    /// Which part had its turn.
    last: usize,
}

impl Part {
    fn new(places: Vec<stones::Place>, area: Area) -> Self {
        Self {
            places,
            area,
            range: Range::Distant,
            surface: None,
            meshes: Default::default(),
            stale: true,
            flat: None,
            old: true,
        }
    }
}

impl Quarter {
    fn of(parts: Vec<Part>, area: Area, clear: bool) -> Self {
        Self {
            parts,
            area,
            clear,
            added: false,
            range: Range::Distant,
            whole: None,
            stale: true,
            last: 0,
        }
    }

    pub fn all(plan: &Plan) -> Vec<Self> {
        let quarter = |groups: Vec<stones::Group>| {
            let clear = groups[0].places[0].0 == CLEAR;
            let areas = groups.iter().map(|group| group.area);
            let area = areas.reduce(around).expect("no quarter is empty");
            let parts = groups.into_iter().map(|g| Part::new(g.places, g.area));
            Self::of(parts.collect(), area, clear)
        };
        stones::quarters(plan).into_iter().map(quarter).collect()
    }

    /// More seats came, from the `first` one on. What shows in no part yet has one of its
    /// own, together with all others of these.
    pub fn grow(all: &mut Vec<Self>, plan: &Plan, first: usize) {
        for (place, area) in stones::parts_of(plan, &plan.seats[first..]) {
            let clear = place.0 == CLEAR;
            let holds = |part: &Part| part.places.contains(&place);
            let there = all.iter().position(|q| q.parts.iter().any(holds));
            let added = || all.iter().position(|q| q.added && q.clear == clear);
            let i = there.or_else(added).unwrap_or(all.len());
            if i == all.len() {
                let mut quarter = Self::of(Vec::new(), area, clear);
                quarter.added = true;
                all.push(quarter);
            }
            let quarter = &mut all[i];
            quarter.area = around(quarter.area, area);
            match quarter.parts.iter_mut().find(|part| holds(part)) {
                Some(part) => part.area = around(part.area, area),
                None => quarter.parts.push(Part::new(vec![place], area)),
            }
        }
    }

    /// Whether all of it was drawn at least once.
    pub fn built(&self) -> bool {
        let drawn = |part: &Part| part.surface.is_some() || !part.stale;
        self.whole.is_some() || !self.stale || self.parts.iter().all(drawn)
    }

    /// What of it light does not go through.
    pub fn surfaces(&self) -> impl Iterator<Item = &clip::Surface> {
        let parts = self.parts.iter().filter_map(|p| p.surface.as_ref());
        let all = self.whole.iter().chain(parts);
        all.filter(|_| !self.clear)
    }

    /// Something changed in the places that this tells.
    pub fn spoil(&mut self, changed: impl Fn(stones::Place) -> bool) {
        for part in &mut self.parts {
            if part.places.iter().any(|&place| changed(place)) {
                (part.stale, part.old) = (true, true);
                part.meshes = Default::default();
            }
        }
    }

    /// Look again how far away an `eye` in the room is.
    pub fn look(&mut self, eye: Vector3) {
        let eye = [eye.x, eye.y, eye.z].map(|v| v as f32);
        self.range = self.range.next(self.area, eye);
        for part in &mut self.parts {
            let next = part.range.next(part.area, eye);
            part.stale |= next != part.range;
            part.range = next;
        }
    }

    /// Draw one part anew if that is due, with what `add` adds for a place. What
    /// was there stays until all that takes its place is ready.
    pub fn mend(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        (looks, meshes): (&Looks, &mut MeshCache),
        plan: &Plan,
        add: impl Fn(&mut Skin, stones::Place, Range),
    ) -> Result<bool, String> {
        let made = |part: &Part, range| {
            let mut skin = Skin::default();
            for &place in &part.places {
                add(&mut skin, place, range);
            }
            skin.blacken(plan);
            skin
        };
        let show = |gpu: &mut GpuApp, geometry| {
            let node = mount(gpu, parent, looks, usize::from(self.clear), geometry)?;
            clip::Surface::mounted(gpu, node)
        };
        let remove = |gpu: &mut GpuApp, old: &mut Option<clip::Surface>| match old.take() {
            Some(old) => gpu.dispose(old.node).map_err(|e| e.to_string()),
            None => Ok(()),
        };
        let parts = &mut self.parts;
        if self.range != Range::Distant {
            if let Some(i) = stones::turn(&mut self.last, parts.len(), |i| parts[i].stale) {
                let part = &mut parts[i];
                let level = part.range as usize;
                let geometry = if let Some(saved) = part.meshes[level].upgrade() {
                    Some(saved)
                } else {
                    let skin = made(part, part.range);
                    if skin.indices.is_empty() {
                        None
                    } else {
                        let geometry = mesh(skin, &[])?;
                        part.meshes[level] = meshes.remember(&geometry, mesh_bytes(&geometry));
                        Some(geometry)
                    }
                };
                remove(gpu, &mut part.surface)?;
                part.surface = geometry.map(|g| show(gpu, g)).transpose()?;
                part.stale = false;
                return Ok(true);
            }
            remove(gpu, &mut self.whole)?;
            self.stale = true;
            for part in parts {
                (part.flat, part.old) = (None, true);
            }
            return Ok(false);
        }
        if let Some(i) = stones::turn(&mut self.last, parts.len(), |i| parts[i].old) {
            parts[i].flat = Some(made(&parts[i], Range::Distant));
            parts[i].old = false;
            self.stale = true;
        }
        if parts.iter().any(|part| part.flat.is_none()) {
            return Ok(true);
        }
        let busy = self.stale;
        if self.stale {
            let mut skin = Skin::default();
            parts
                .iter()
                .flat_map(|part| &part.flat)
                .for_each(|flat| skin.join(flat));
            remove(gpu, &mut self.whole)?;
            self.whole = if skin.indices.is_empty() {
                None
            } else {
                Some(show(gpu, mesh(skin, &[])?)?)
            };
            self.stale = false;
        }
        for part in parts {
            remove(gpu, &mut part.surface)?;
            part.stale = true;
        }
        Ok(busy)
    }
}
