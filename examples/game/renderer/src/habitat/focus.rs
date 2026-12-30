//! Close inspection of individual native plants. The room mesh remains
//! resident. An extra draw substitutes complete crowns for selected coarse
//! roots, without touching wind coefficients, surface IDs or growth state.
use super::{botany, Cover, PitRoomContext, Recipe, Root, Species};
use botany::{Detail, PlantTexture};
use game_sim::mobpit::earth::Excavation;

const MAX_CROWNS: usize = 20;
const MAX_TRIS: usize = 4800;
const MAX_TRIALS: usize = 32;
const RECHECK_M: f32 = 1.15;
const MAX_DIST_M: f32 = 5.6;

/// A near window spans at most two rooms in either direction. Each gets a
/// column of the uniform. A row stores the full plant ID, so hash collisions
/// cannot hide a different plant. Unselected entries have the reserved ID 0.
pub(crate) const ROWS: usize = 64;
pub(crate) type Mask = [[u32; 4]; ROWS];

#[derive(Clone, Copy)]
struct Specimen {
    root: Root,
    id: u32,
    vertices: usize,
}

// The resident 5 x 5 window never aliases a page, even across signed
// room boundaries. A single bit hides a whole plant or a furrow segment.
// Slot, ordinal, substitution column and tissue fit exactly in f32.
const SIDE: i32 = 5;
const ROOTS: usize = 1 << 14;
pub(crate) const PAGE: usize = ROOTS / 8;
pub(crate) const BYTES: usize = PAGE * (SIDE * SIDE) as usize;
const _: () = assert!(BYTES * 8 * 4 * 8 < 1 << 24);

// A 16×16 Hilbert curve keeps consecutive plants close on both axes.
// The camera can then trim much of the cover at each end of one draw.
fn cell_order(at: [f32; 2]) -> u8 {
    use game_sim::arena::HALF;
    let [mut x, mut z] = at.map(|p| (((p + HALF) * (8. / HALF)) as u8).min(15));
    let mut order = 0;
    for bit in (0..4).rev() {
        let (a, b) = ((x >> bit) & 1, (z >> bit) & 1);
        order = order * 4 + ((3 * a) ^ b);
        if b == 0 {
            if a == 1 {
                x = 15 - x;
                z = 15 - z;
            }
            std::mem::swap(&mut x, &mut z);
        }
    }
    order
}

/// Order the index spans by the sites of complete plants, retaining all
/// vertex numbers, including those that seed procedural leaf patterns.
/// The author emits a contiguous, independent run of faces for each root.
pub(crate) fn spatial_faces(
    indices: Vec<u32>,
    sites: impl Iterator<Item = (usize, [f32; 2])>,
) -> Vec<u32> {
    let mut ranges = Vec::with_capacity(sites.size_hint().0);
    let mut cursor = 0;
    for (end, at) in sites {
        let start = cursor;
        cursor += indices[start..].partition_point(|&i| (i as usize) < end);
        if !cursor.is_multiple_of(3) {
            return indices;
        }
        ranges.push((cell_order(at), start, cursor));
    }
    ranges.sort_unstable();
    let mut ordered = Vec::with_capacity(indices.len());
    for (_, first, end) in ranges {
        ordered.extend_from_slice(&indices[first..end]);
    }
    ordered.extend_from_slice(&indices[cursor..]);
    ordered
}

#[derive(Clone, Default)]
pub(crate) struct Catalogue {
    slot: usize,
    column: u32,
    anchors: Vec<([f32; 2], u32)>,
    hidden: Vec<u8>,
    spans: Vec<(usize, u32)>,
    specimens: Vec<Specimen>,
    end: usize,
}

#[derive(Default)]
pub(crate) struct DetailPatch {
    pub mesh: Cover,
    pub keys: Vec<u32>,
}

/// The ordered plants and requested detail fully determine the patch for
/// this catalogue. Compare every candidate before applying the triangle
/// budget, since a change in detail may let a previously skipped plant fit.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Selection(Vec<(usize, Detail)>);

#[derive(Clone, Copy)]
pub(crate) struct View {
    pub eye: [f32; 3],
    pub player: [f32; 3],
    /// Heading in the room grid for an immersive camera. An elevated
    /// orbit can see the full circle around its target.
    pub heading: Option<[f32; 2]>,
}

fn distance2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

impl View {
    pub fn changed(self, next: Self) -> bool {
        let turn = match (self.heading, next.heading) {
            (Some([x, z]), Some([a, b])) => x * a + z * b < 0.91,
            (None, None) => false,
            _ => true,
        };
        turn || distance2(self.eye, next.eye).max(distance2(self.player, next.player))
            >= RECHECK_M * RECHECK_M
    }

    fn distance(self, root: &Root) -> f32 {
        let [x, bottom, z] = root.position;
        let height = root.height * root.state.growth;
        let near = |pos: [f32; 3]| {
            let y = pos[1].clamp(bottom, bottom + height.max(0.));
            distance2(pos, [x, y, z])
        };
        // In orbit, both the player and a low camera can inspect a plant.
        near(self.player).min(near(self.eye)).sqrt()
    }
}

pub(crate) fn write_mask(mask: &mut Mask, id: u32) {
    mask[(id as usize >> 2) % ROWS][(id & 3) as usize] = id;
}

impl Catalogue {
    pub fn room(ctx: &PitRoomContext) -> Self {
        Self {
            slot: (ctx.x.rem_euclid(SIDE) + SIDE * ctx.y.rem_euclid(SIDE)) as usize,
            column: (ctx.x & 1) as u32 + 2 * (ctx.y & 1) as u32,
            ..Default::default()
        }
    }

    pub fn offset(&self) -> usize {
        self.slot * PAGE
    }

    /// All vertices of a plant carry a common address in the ordinary
    /// tissue tag. A four-corner cell loses support at any of its corners.
    pub fn anchor(&mut self, end: usize, at: &[[f32; 2]]) -> u32 {
        if end <= self.end {
            return 0;
        }
        let next = self.spans.len() + 1;
        debug_assert!(next < ROOTS, "room exceeded the cover address space");
        if next >= ROOTS {
            return 0;
        }
        let id = (((self.slot * ROOTS + next) as u32) << 2) | self.column;
        self.anchors.extend(at.iter().map(|&p| (p, id)));
        self.spans.push((end, id));
        self.end = end;
        id
    }

    pub fn excavate(&mut self, cuts: &Excavation) -> &[u8] {
        self.hidden.resize(PAGE, 0);
        self.hidden.fill(0);
        if !cuts.is_empty() {
            for &([x, z], id) in &self.anchors {
                if cuts.disturbed(x, z) {
                    let bit = (id >> 2) as usize % ROOTS;
                    self.hidden[bit / 8] |= 1 << (bit % 8);
                }
            }
        }
        &self.hidden
    }

    pub fn hidden(&self, id: u32) -> bool {
        let bit = (id >> 2) as usize % ROOTS;
        self.hidden
            .get(bit / 8)
            .is_some_and(|b| b & (1 << (bit % 8)) != 0)
    }

    /// Register the whole plant, including roots that do not get a
    /// close-up mesh. They still lose their footing in a crater.
    pub fn record(&mut self, root: &Root, vertices: usize, near: bool) {
        let [x, _, z] = root.position;
        let id = self.anchor(self.end + vertices, &[[x, z]]);
        if id == 0 || !near {
            return;
        }
        let info = root.species.info();
        let eligible = root.species != Species::Fig
            && root.pebble.is_none()
            && root.surface.is_none()
            && root.strand.is_none()
            && !info.animal
            && !info.floating()
            && !info.submerged()
            && root.state.growth > 0.12
            && root.height >= 0.10
            && self.specimens.len() < 8192;
        if eligible {
            self.specimens.push(Specimen {
                root: *root,
                id,
                vertices,
            });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.specimens.is_empty()
    }

    pub fn id_at(&self, vertex: usize) -> u32 {
        let i = self.spans.partition_point(|(end, _)| *end <= vertex);
        self.spans.get(i).map_or(0, |&(_, id)| id)
    }

    /// Reorder complete opaque plants after computing normals. The vertex
    /// numbers, edit bits, wind coefficients and close-up tags stay intact.
    /// Untagged additions such as climbers keep their original suffix.
    pub fn ordered_faces(&self, indices: Vec<u32>) -> Vec<u32> {
        if self.spans.len() < 64 {
            return indices;
        }
        let mut anchors = self.anchors.iter();
        let sites = self.spans.iter().map_while(|&(end, id)| {
            let &(at, _) = anchors.find(|&&(_, tag)| tag == id)?;
            Some((end, at))
        });
        spatial_faces(indices, sites)
    }

    /// The low three bits select one of eight tissue maps. The higher bits
    /// tag the entire plant. Both values are exactly representable in f32.
    pub fn tags<'a>(&'a self, maps: &'a [PlantTexture]) -> impl Iterator<Item = u32> + 'a {
        let mut spans = self.spans.iter();
        let mut span = spans.next();
        maps.iter().enumerate().map(move |(i, map)| {
            if span.is_some_and(|s| i >= s.0) {
                span = spans.next();
            }
            span.map_or(0, |s| s.1 << 3) | (*map as u32)
        })
    }

    pub fn select(&self, view: View, previous: &[u32]) -> Selection {
        let mut choices = Vec::new();
        for (i, s) in self.specimens.iter().enumerate() {
            if self.hidden(s.id) {
                continue;
            }
            let distance = view.distance(&s.root);
            if distance > MAX_DIST_M {
                continue;
            }
            let info = s.root.species.info();
            let desired = info.detail(distance);
            if desired < Detail::Mid {
                continue;
            }
            let interest = match info.recipe {
                Recipe::Fern | Recipe::Umbel | Recipe::Rose | Recipe::Vine | Recipe::Fruit => 1.05,
                Recipe::Grass | Recipe::Straw | Recipe::Reed => 0.,
                _ => 0.55,
            };
            let retained = if previous.contains(&s.id) { 0.70 } else { 0. };
            // Favour the visible half-space in first person. A short
            // margin leaves complete crowns around the edge of the view.
            let off_axis = if let Some([x, z]) = view.heading {
                let dx = s.root.position[0] - view.eye[0];
                let dz = s.root.position[2] - view.eye[2];
                let along = dx * x + dz * z;
                if along < -0.35 {
                    continue;
                }
                2.4 * (1. - along / dx.hypot(dz).max(0.2))
            } else {
                0.
            };
            let score = distance - interest - retained + off_axis;
            choices.push((score, desired, i));
        }
        // Specimens are recorded in increasing ID order.
        choices.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.2.cmp(&b.2)));
        Selection(
            choices
                .into_iter()
                .take(MAX_TRIALS)
                .map(|(_, detail, i)| (i, detail))
                .collect(),
        )
    }

    pub fn compose(&self, selection: &Selection) -> DetailPatch {
        let mut patch = DetailPatch::default();
        let mut occupied = [false; ROWS];
        for &(i, desired) in &selection.0 {
            if patch.keys.len() >= MAX_CROWNS || patch.mesh.triangle_count() + 24 > MAX_TRIS {
                break;
            }
            let s = &self.specimens[i];
            let slot = (s.id as usize >> 2) % ROWS;
            if occupied[slot] {
                continue;
            }
            let free = MAX_TRIS - patch.mesh.triangle_count();
            let mut detail = desired;
            loop {
                let plant = botany::get_plant_data(&s.root, detail);
                if plant.wind.len() / 2 <= s.vertices {
                    break;
                }
                if plant.triangle_count() <= free {
                    occupied[slot] = true;
                    patch.keys.push(s.id);
                    patch.mesh.append(plant);
                    break;
                }
                detail = match detail {
                    Detail::Macro => Detail::Near,
                    Detail::Near => Detail::Mid,
                    _ => break,
                };
            }
        }
        patch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habitat::{grow_cover, plants};
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    fn view(x: f32, y: f32) -> View {
        View {
            eye: [x, 1.62, y],
            player: [x, 0.8, y],
            heading: None,
        }
    }

    #[test]
    fn consecutive_cover_cells_share_a_boundary() {
        use game_sim::arena::HALF;
        let center = |x: i32| (x as f32 + 0.5) * HALF / 8. - HALF;
        let mut cells = [(0i32, 0i32); 256];
        for x in 0..16 {
            for z in 0..16 {
                let index = cell_order([center(x), center(z)]);
                cells[usize::from(index)] = (x, z);
            }
        }
        for &[(x, z), (u, v)] in cells.array_windows() {
            assert_eq!(x.abs_diff(u) + z.abs_diff(v), 1);
        }
    }

    #[test]
    fn spatial_order_keeps_each_root_intact_and_untagged_additions_last() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 2,
            y: -7,
        };
        let roots = plants(&ctx, &pit_room(&ctx), &terrain(&ctx));
        let (mut mesh, catalogue) = grow_cover(&roots, Detail::Mid, &ctx);
        let end = catalogue.end as u32;
        let extra = [end, end + 1, end + 2];
        mesh.indices.extend(extra);
        let ordered = catalogue.ordered_faces(mesh.indices.clone());
        assert_ne!(ordered, mesh.indices);
        assert!(ordered.ends_with(&extra));
        let by_root = |indices: &[u32]| {
            let mut result = std::collections::BTreeMap::<u32, Vec<u32>>::new();
            let (faces, tail) = indices.as_chunks::<3>();
            assert!(tail.is_empty());
            for face in faces {
                let id = catalogue.id_at(face[0] as usize);
                assert!(face.iter().all(|&i| catalogue.id_at(i as usize) == id));
                result.entry(id).or_default().extend_from_slice(face);
            }
            result
        };
        assert_eq!(by_root(&ordered), by_root(&mesh.indices));
    }

    #[test]
    fn cover_pages_match_the_shader_in_a_signed_window_and_remove_complete_roots() {
        let mut offsets = std::collections::BTreeSet::new();
        for x in -3..=1 {
            for y in -1..=3 {
                let ctx = PitRoomContext {
                    x,
                    y,
                    seed: DEFAULT_SEED,
                };
                let offset = Catalogue::room(&ctx).offset();
                assert!(offset + PAGE <= BYTES && offsets.insert(offset));
            }
        }
        let ctx = PitRoomContext {
            x: 4,
            y: 0,
            seed: DEFAULT_SEED,
        };
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        let (x, z) = (-0.5, 4.5);
        let h = room.terrain().surface(x, z).unwrap().0;
        assert!(room.excavate([x, z, h]));
        let roots: Vec<_> = (0..42)
            .map(|i| {
                Root::new(
                    Species::OstrichFern,
                    [if i % 2 == 0 { x } else { 8. }, h, z],
                    i,
                )
            })
            .collect();
        for detail in [Detail::Mid, Detail::Near] {
            let (mesh, mut cat) = grow_cover(&roots, detail, &ctx);
            let offset = cat.offset();
            let page = cat.excavate(room.cuts()).to_vec();
            let tags = cat.tags(&mesh.maps).collect::<Vec<_>>();
            assert!(page.contains(&0) && page.iter().any(|b| *b != 0));
            for (&([a, _], id), &(_, tag)) in cat.anchors.iter().zip(&cat.spans) {
                assert_eq!(id, tag);
                let bit = (id >> 2) as usize;
                let word = bit / 32 * 4 - offset;
                let bits = u32::from_le_bytes(page[word..word + 4].try_into().unwrap());
                assert_eq!(bits & (1 << (bit % 32)) != 0, a == x);
                assert_eq!(cat.hidden(id), a == x);
            }
            assert!(cat.compose(&cat.select(view(x, z), &[])).keys.is_empty());
            assert!(cat.excavate(&Default::default()).iter().all(|v| *v == 0));
            assert_eq!(cat.tags(&mesh.maps).collect::<Vec<_>>(), tags);
        }
    }

    #[test]
    fn a_view_change_reuses_the_same_crowns_only_at_the_same_detail() {
        let mut plants = Catalogue::default();
        plants.record(&Root::new(Species::OstrichFern, [0.; 3], 7), 4, true);
        let near = plants.select(view(2., 0.), &[]);
        assert_eq!(near.0, [(0, Detail::Near)]);
        let orbit = view(0., 2.);
        assert!(view(2., 0.).changed(orbit));
        assert_eq!(near, plants.select(orbit, &[]));
        let farther = plants.select(view(0., 5.), &[]);
        assert_eq!(farther.0, [(0, Detail::Mid)]);
        assert_ne!(near, farther);
    }

    #[test]
    fn one_native_crown_replaces_each_selected_root_even_at_signed_corners() {
        let mut mask = [[0; 4]; ROWS];
        let mut keys = Vec::new();
        for x in -1..=0 {
            for y in -1..=0 {
                let ctx = PitRoomContext {
                    x,
                    y,
                    seed: DEFAULT_SEED,
                };
                let roots: Vec<_> = (0..1024)
                    .map(|i| {
                        let species = [
                            Species::OstrichFern,
                            Species::ShrubRose,
                            Species::Lawn,
                            Species::WoodFern,
                        ][i % 4];
                        Root::new(
                            species,
                            [
                                (i % 32) as f32 * 0.22 - 3.5,
                                0.,
                                (i / 32) as f32 * 0.22 - 3.5,
                            ],
                            i as u32,
                        )
                    })
                    .collect();
                let (batch, catalogue) = grow_cover(&roots, Detail::Near, &ctx);
                assert!(!catalogue.is_empty());
                let tags = catalogue.tags(&batch.maps).collect::<Vec<_>>();
                assert_eq!(tags.len(), batch.positions.len() / 3);
                for (i, tag) in tags.iter().enumerate() {
                    assert_eq!(*tag & 7, batch.maps[i] as u32);
                    assert_eq!(*tag >> 3, catalogue.id_at(i));
                    assert_eq!((*tag as f32 + 1.) as u32, *tag + 1);
                }
                for tri in batch.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|v| tags[v as usize] >> 3);
                    assert!(a == b && b == c);
                }
                let selected = catalogue.select(view(0., 0.), &[]);
                let patch = catalogue.compose(&selected);
                assert!(!patch.keys.is_empty() && patch.keys.len() <= MAX_CROWNS);
                assert!(patch.mesh.triangle_count() <= MAX_TRIS);
                assert_eq!(
                    patch.mesh.positions,
                    catalogue.compose(&selected).mesh.positions
                );
                let mut visible = 0;
                for id in patch.keys {
                    write_mask(&mut mask, id);
                    keys.push(id);
                    visible += catalogue
                        .specimens
                        .iter()
                        .find(|s| s.id == id)
                        .unwrap()
                        .vertices;
                }
                assert!(patch.mesh.positions.len() > visible * 3);
                assert_eq!(catalogue.id_at(tags.len()), 0);
            }
        }
        for key in &keys {
            assert_eq!(mask[(*key as usize >> 2) % ROWS][(*key & 3) as usize], *key);
        }
        assert_eq!(
            keys.len(),
            mask.as_flattened().iter().filter(|k| **k != 0).count()
        );
    }

    #[test]
    fn camera_hysteresis_and_ecological_exclusions_keep_the_patch_local() {
        assert!(!view(0., 0.).changed(view(0.6, 0.4)));
        assert!(view(0., 0.).changed(view(1.4, -0.2)));
        let ctx = PitRoomContext {
            x: 22,
            y: -16,
            seed: DEFAULT_SEED,
        };
        let roots = plants(&ctx, &pit_room(&ctx), &terrain(&ctx));
        let (_, cat) = grow_cover(&roots, Detail::Near, &ctx);
        let east = View {
            heading: Some([1., 0.]),
            ..view(4.5, 4.5)
        };
        let west = View {
            heading: Some([-1., 0.]),
            ..east
        };
        assert!(east.changed(west));
        assert!(east.changed(view(4.5, 4.5)));
        assert!(!east.changed(View {
            heading: Some([0.96, 0.28]),
            ..east
        }));
        let selected = cat.select(east, &[]);
        assert_ne!(selected, cat.select(west, &[]));
        let looking = cat.compose(&selected);
        assert!(!looking.keys.is_empty());
        for k in looking.keys {
            let point = cat
                .specimens
                .iter()
                .find(|s| s.id == k)
                .unwrap()
                .root
                .position;
            assert!(point[0] >= 4.15);
        }
        let patch = cat.compose(&cat.select(view(4.5, 4.5), &[]));
        assert!(!patch.keys.is_empty());
        assert!(cat
            .compose(&cat.select(view(-40., 0.), &patch.keys))
            .keys
            .is_empty());
        assert!(grow_cover(&roots, Detail::Mid, &ctx).1.is_empty());
        let mut lost = Root::new(Species::OstrichFern, [1., 0., 0.], 721);
        lost.state.growth = 0.;
        let excluded = [
            lost,
            Root::new(Species::WhiteWaterLily, [0., 0., 0.], 3),
            Root::new(Species::Fig, [0., 0., 1.], 4),
        ];
        let (_, empty) = grow_cover(&excluded, Detail::Near, &ctx);
        assert!(empty.is_empty());
    }
}
