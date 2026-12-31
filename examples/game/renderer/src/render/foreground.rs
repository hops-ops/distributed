//! Draw the extra botanical detail through the ordinary plant shader.
//! Install a replacement and its coarse-plant mask together, so no frame
//! contains a missing plant or overlapping copies of the same crown.
use super::*;
use crate::drip_sites::{survey, Leaf};
use close_plants::{Catalogue, Selection, View};

pub(super) struct Prepared {
    pub geometry: Arc<BufferGeometry>,
    pub sites: Vec<Leaf>,
    pub catalogue: Catalogue,
}
impl Prepared {
    pub fn new(
        batch: habitat::Cover,
        catalogue: Catalogue,
        detail: Detail,
    ) -> Result<Self, String> {
        let sites = if detail >= Detail::Mid {
            survey(&batch)
        } else {
            Vec::new()
        };
        Ok(Self {
            geometry: geometry(batch, &catalogue)?,
            sites,
            catalogue,
        })
    }
}

pub(super) fn geometry(
    batch: habitat::Cover,
    catalogue: &Catalogue,
) -> Result<Arc<BufferGeometry>, String> {
    // Compute normals across UV seams before moving out the attributes.
    let normals = batch.normals();
    let indices = catalogue.ordered_faces(batch.indices);
    let mut geometry = attribute_mesh(batch.positions, batch.wind, indices)?;
    geometry.set_attribute(
        "normal",
        Attribute::F32(BufferAttribute::new(normals, 3, false).map_err(|e| e.to_string())?),
    );
    set_layer_colors(&mut geometry, &batch.colors, catalogue.tags(&batch.maps))?;
    geometry.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(batch.texcoords, 2, false).map_err(|e| e.to_string())?),
    );
    Ok(Arc::new(geometry))
}

pub(super) fn spawn(
    gpu: &mut GpuApp,
    parent: Object3D,
    geometry: Arc<BufferGeometry>,
    plants: &Vegetation,
) -> Result<clip::Surface, String> {
    let handle = gpu
        .spawn_with_material(
            parent,
            Arc::clone(&geometry),
            Arc::clone(&plants.material),
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    gpu.scene_mut()
        .get_mut(handle)
        .map_err(|e| e.to_string())?
        .receive_shadow = true;
    Ok(clip::Surface::plants(handle, &geometry))
}

#[derive(Default)]
pub(super) struct Foreground {
    catalogue: Catalogue,
    base_sites: Vec<Leaf>,
    last: Option<(View, Selection)>,
    keys: Vec<u32>,
    pub crowns: Option<clip::Surface>,
    triangles: usize,
}

impl Foreground {
    pub fn is_empty(&self) -> bool {
        self.catalogue.is_empty()
    }

    pub fn install(&mut self, catalogue: Catalogue, sites: Vec<Leaf>) {
        self.catalogue = catalogue;
        self.base_sites = sites;
    }

    /// Replace one 2 KiB page instead of growing and uploading a room of
    /// plants for every shot. Apply the same cut to close views and rain.
    pub fn excavate(
        &mut self,
        gpu: &mut GpuApp,
        plants: &Vegetation,
        cuts: &game_sim::mobpit::earth::Excavation,
    ) -> Result<Vec<Leaf>, String> {
        let offset = self.catalogue.offset();
        plants
            .uprooted
            .write(gpu.renderer(), offset as u64, self.catalogue.excavate(cuts))
            .map_err(|e| e.to_string())?;
        self.last = None;
        if self.keys.iter().any(|&id| self.catalogue.hidden(id)) {
            if let Some(old) = self.crowns.take() {
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
            self.keys.clear();
            self.triangles = 0;
        }
        Ok(self
            .base_sites
            .iter()
            .copied()
            .filter(|leaf| !self.catalogue.hidden(self.catalogue.id_at(leaf.vertex)))
            .collect())
    }

    pub fn stats(&self) -> [u32; 2] {
        [self.keys.len() as u32, self.triangles as u32]
    }
    pub fn clear(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        if let Some(old) = self.crowns.take() {
            gpu.dispose(old.node).map_err(|e| e.to_string())?;
        }
        *self = Self::default();
        Ok(())
    }

    pub fn update(
        &mut self,
        gpu: &mut GpuApp,
        parent: Object3D,
        plants: &mut Vegetation,
        view: View,
        budget: &mut StreamBudget,
    ) -> Result<Option<Vec<Leaf>>, String> {
        let mut sites = None;
        if self
            .last
            .as_ref()
            .is_none_or(|(last, _)| last.changed(view))
            && !budget.busy
            && budget.admit(false)
        {
            let selection = self.catalogue.select(view, &self.keys);
            let patch = self
                .last
                .as_ref()
                .is_none_or(|(_, old)| *old != selection)
                .then(|| self.catalogue.compose(&selection));
            if let Some(patch) = patch.filter(|p| !self.keys.is_empty() || !p.keys.is_empty()) {
                let mut active = self
                    .base_sites
                    .iter()
                    .copied()
                    .filter(|leaf| {
                        let id = self.catalogue.id_at(leaf.vertex);
                        !self.catalogue.hidden(id) && !patch.keys.contains(&id)
                    })
                    .collect::<Vec<_>>();
                self.triangles = patch.mesh.triangle_count();
                let next = if patch.keys.is_empty() {
                    None
                } else {
                    active.extend(survey(&patch.mesh));
                    let mesh = geometry(patch.mesh, &Catalogue::default())?;
                    Some(spawn(gpu, parent, mesh, plants)?)
                };
                if let Some(old) = self.crowns.take() {
                    gpu.dispose(old.node).map_err(|e| e.to_string())?;
                }
                self.crowns = next;
                self.keys = patch.keys;
                sites = Some(active);
            }
            self.last = Some((view, selection));
        }
        for &id in &self.keys {
            close_plants::write_mask(&mut plants.substitutions, id);
        }
        Ok(sites)
    }
}
