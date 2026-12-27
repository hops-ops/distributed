//! Close inspection of individual native plants. The room mesh remains
//! resident. An extra draw substitutes complete crowns for selected coarse
//! roots, without touching wind coefficients, surface IDs or growth state.
use super::{botany, Cover, PitRoomContext, Recipe, Root, Species};
use botany::{Detail, PlantTexture};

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

#[derive(Default)]
pub(crate) struct Catalogue {
    spans: Vec<(usize, u32)>,
    specimens: Vec<Specimen>,
    end: usize,
}

#[derive(Default)]
pub(crate) struct DetailPatch {
    pub mesh: Cover,
    pub keys: Vec<u32>,
}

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
    /// Called from the generator once per emitted root, before garden rows
    /// and the other independently detailed surfaces join the batch.
    pub fn record(&mut self, ctx: &PitRoomContext, root: &Root, vertices: usize) {
        if vertices == 0 {
            return;
        }
        self.end += vertices;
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
        let id = if eligible {
            let column = (ctx.x & 1) as u32 + 2 * (ctx.y & 1) as u32;
            let id = ((self.specimens.len() as u32 + 1) << 2) | column;
            self.specimens.push(Specimen {
                root: *root,
                id,
                vertices,
            });
            id
        } else {
            0
        };
        self.spans.push((self.end, id));
    }

    pub fn is_empty(&self) -> bool {
        self.specimens.is_empty()
    }

    pub fn id_at(&self, vertex: usize) -> u32 {
        let i = self.spans.partition_point(|(end, _)| *end <= vertex);
        self.spans.get(i).map_or(0, |&(_, id)| id)
    }

    /// The low five bits select a tissue map or the shape of a leaf. The higher
    /// bits tag the entire plant. Both values are exactly representable in f32.
    pub fn tags<'a>(&'a self, maps: &'a [PlantTexture]) -> impl Iterator<Item = u32> + 'a {
        let mut spans = self.spans.iter();
        let mut span = spans.next();
        maps.iter().enumerate().map(move |(i, map)| {
            if span.is_some_and(|s| i >= s.0) {
                span = spans.next();
            }
            span.map_or(0, |s| s.1 << 5) | (*map as u32)
        })
    }

    pub fn compose(&self, view: View, previous: &[u32]) -> DetailPatch {
        let mut choices = Vec::new();
        for s in &self.specimens {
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
            choices.push((score, desired, s));
        }
        choices.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.2.id.cmp(&b.2.id)));
        let mut patch = DetailPatch::default();
        let mut occupied = [false; ROWS];
        for (_, desired, s) in choices.into_iter().take(MAX_TRIALS) {
            if patch.keys.len() >= MAX_CROWNS || patch.mesh.triangle_count() + 24 > MAX_TRIS {
                break;
            }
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
                    assert_eq!(*tag & 31, batch.maps[i] as u32);
                    assert_eq!(*tag >> 5, catalogue.id_at(i));
                    assert_eq!((*tag as f32 + 1.) as u32, *tag + 1);
                }
                for tri in batch.indices.as_chunks::<3>().0 {
                    let [a, b, c] = tri.map(|v| tags[v as usize] >> 5);
                    assert!(a == b && b == c);
                }
                let patch = catalogue.compose(view(0., 0.), &[]);
                assert!(!patch.keys.is_empty() && patch.keys.len() <= MAX_CROWNS);
                assert!(patch.mesh.triangle_count() <= MAX_TRIS);
                assert_eq!(
                    patch.mesh.positions,
                    catalogue.compose(view(0., 0.), &[]).mesh.positions
                );
                let mut visible = 0;
                for id in patch.keys {
                    write_mask(&mut mask, id);
                    keys.push(id);
                    visible += catalogue.specimens[(id >> 2) as usize - 1].vertices;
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
        let looking = cat.compose(east, &[]);
        assert!(!looking.keys.is_empty());
        for k in looking.keys {
            let point = cat.specimens[(k >> 2) as usize - 1].root.position;
            assert!(point[0] >= 4.15);
        }
        let patch = cat.compose(view(4.5, 4.5), &[]);
        assert!(!patch.keys.is_empty());
        assert!(cat.compose(view(-40., 0.), &patch.keys).keys.is_empty());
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
