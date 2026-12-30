//! Streaming geometry for the mountains. Sampling, the horizon and all
//! vertex attributes come from the same elevation field. The persistent
//! base can draw every non-level tile before a single detail page arrives.

use distributed_game_three::visibility::{
    screen_lod, Bounds, GridMeshlet, Hierarchy, PageRequest, PageTable,
};
use glam::Vec3;

const EDGE: usize = GridMeshlet::EDGE;

/// Five pairs of floats, matching the storage layout in vista_far.wgsl.
#[derive(Copy, Clone, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Post {
    pub point: [f32; 3],
    pub normal: [f32; 3],
    pub rock: [f32; 2],
    pub phase: [f32; 2],
}

fn normals(side: usize, posts: &mut [Post]) {
    // Area-weight the same two faces per cell as the full-resolution
    // surface, before splitting. Shared border vertices keep both sides'
    // contributions, independent of which neighbour is resident.
    for row in 0..side - 1 {
        for col in 0..side - 1 {
            let a = row * side + col;
            let b = a + side;
            if [a, a + 1, b, b + 1]
                .iter()
                .all(|&i| posts[i].point[1] == 0.)
            {
                continue;
            }
            for face in [[a, b + 1, a + 1], [a, b, b + 1]] {
                let [i, j, k] = face.map(|i| Vec3::from_array(posts[i].point));
                let normal = (j - i).cross(k - i);
                for v in face {
                    posts[v].normal = (Vec3::from_array(posts[v].normal) + normal).to_array();
                }
            }
        }
    }
    for post in posts.iter_mut() {
        post.normal = Vec3::from_array(post.normal)
            .normalize_or(Vec3::Y)
            .to_array();
    }
}

pub struct Pages {
    bounds: Hierarchy,
    errors: Vec<f64>,
    refined: Vec<bool>,
    detail: Vec<Post>,
    table: PageTable,
    posts_per_page: usize,
    requests: Vec<PageRequest>,
    visible: Vec<(usize, bool)>,
    /// (base tile, detail slot) ordered by draw level.
    pub draws: [Vec<[u32; 2]>; 2],
}

pub struct View {
    /// Camera relative to the middle of the sheet, Z reflected.
    pub eye: [f64; 3],
    pub forward: [f64; 3],
    pub focal_pixels: f64,
    /// Radius of the lowered rim, relative to the current room.
    pub rim: f64,
    /// Render origin relative to the sheet, Z reflected.
    pub origin: [f64; 2],
    /// None for an exhaustive draw, otherwise the geometry quality tier.
    pub tier: Option<u8>,
}

impl Pages {
    pub fn pack(grid: &GridMeshlet, side: usize, posts: &mut [Post]) -> (Self, Vec<Post>) {
        debug_assert_eq!(side * side, posts.len());
        debug_assert!((side - 1).is_multiple_of(EDGE));
        normals(side, posts);
        let (prefix, extra) = grid.vertices();
        let (mut bounds, mut errors) = (Vec::new(), Vec::new());
        let (mut base, mut detail) = (Vec::new(), Vec::new());
        // Group 4×4 adjacent tiles so whole blocks can be rejected.
        let tiles = (side - 1) / EDGE;
        for by in (0..tiles).step_by(4) {
            for bx in (0..tiles).step_by(4) {
                for y in by..tiles.min(by + 4) {
                    for x in bx..tiles.min(bx + 4) {
                        let at = |i: usize| {
                            let row = y * EDGE + i / (EDGE + 1);
                            let col = x * EDGE + i % (EDGE + 1);
                            posts[row * side + col]
                        };
                        let heights = std::array::from_fn(|i| at(i).point[1]);
                        if heights.iter().all(|&h| h == 0.) {
                            continue;
                        }
                        let [x0, _, z0] = at(0).point.map(f64::from);
                        let [x1, _, z1] = at(GridMeshlet::VERTICES - 1).point.map(f64::from);
                        let min = heights.iter().copied().fold(f32::MAX, f32::min);
                        let max = heights.iter().copied().fold(f32::MIN, f32::max);
                        // The near rim can be lowered by 40 m in deform().
                        bounds.push(Bounds {
                            min: [x0 - 0.01, f64::from(min) - 40.01, -z1 - 0.01],
                            max: [x1 + 0.01, f64::from(max) + 0.01, -z0 + 0.01],
                        });
                        errors.push(f64::from(grid.error(&heights)));
                        base.extend(prefix.iter().copied().map(at));
                        detail.extend(extra.iter().copied().map(at));
                    }
                }
            }
        }
        let pages = Self {
            table: PageTable::new(bounds.len(), std::mem::size_of::<Post>() * extra.len(), 0),
            bounds: Hierarchy::new(bounds),
            refined: vec![false; errors.len()],
            errors,
            detail,
            posts_per_page: extra.len(),
            requests: Vec::new(),
            visible: Vec::new(),
            draws: Default::default(),
        };
        (pages, base)
    }

    /// Report total/visible/refined meshlets, resident/uploaded detail pages,
    /// bytes and the per-frame detail budget. The base and draw lists do
    /// not consume detail bandwidth.
    pub fn select<E>(
        &mut self,
        view: View,
        intersects: impl Fn(Bounds) -> bool,
        mut upload: impl FnMut(usize, &[Post]) -> Result<(), E>,
    ) -> Result<[u32; 7], E> {
        let tier = view.tier.unwrap_or(3).min(3);
        let level = usize::from(tier);
        let page_bytes = self.posts_per_page * std::mem::size_of::<Post>();
        let budget = [16, 32, 64, 128][level] * page_bytes;
        let threshold = crate::room_window::error_pixels(tier);
        let limit = [128, 256, 512, self.errors.len()][level];
        self.table.set_memory_limit(limit * page_bytes);
        self.requests.clear();
        self.visible.clear();
        let exhaustive = view.tier.is_none();
        let [x, z] = view.origin;
        let rim = |b: Bounds| {
            // Any triangle crossing the discontinuity must use the original
            // fine post spacing. Interior tiles are discarded by the shader.
            let near_x = (x - x.clamp(b.min[0], b.max[0])).abs();
            let near_z = (z - z.clamp(b.min[2], b.max[2])).abs();
            near_x.max(near_z) <= view.rim
        };
        self.bounds.visit(
            |b| exhaustive || intersects(b),
            |page, b| {
                let error = if exhaustive || rim(b) {
                    f64::MAX
                } else {
                    b.projected_error(view.eye, view.forward, view.focal_pixels, self.errors[page])
                        .min(f64::MAX)
                };
                let previous = usize::from(!self.refined[page]);
                let fine = screen_lod(previous, &[error], threshold) == 0;
                self.visible.push((page, fine));
                if fine {
                    self.requests.push(PageRequest {
                        page,
                        // Prefer resident winners if their errors are similar.
                        priority: if self.table.slot(page).is_some() {
                            (error * 1.1).min(f64::MAX)
                        } else {
                            error
                        },
                    });
                }
            },
        );
        let stats = self
            .table
            .prepare(&mut self.requests, budget, |slot, page| {
                let at = page * self.posts_per_page;
                upload(
                    slot * page_bytes,
                    &self.detail[at..at + self.posts_per_page],
                )
            })?;
        for batch in &mut self.draws {
            batch.clear();
        }
        self.refined.fill(false);
        for &(page, refine) in &self.visible {
            let slot = self.table.slot(page).filter(|_| refine);
            self.refined[page] = slot.is_some();
            self.draws[usize::from(slot.is_some())].push([page as u32, slot.unwrap_or(0) as u32]);
        }
        Ok([
            self.errors.len() as u32,
            self.visible.len() as u32,
            self.draws[1].len() as u32,
            stats.resident as u32,
            stats.pages as u32,
            stats.bytes as u32,
            budget as u32,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(focal_pixels: f64, tier: Option<u8>) -> View {
        View {
            eye: [0., 0., 256.],
            forward: [0., 0., -1.],
            focal_pixels,
            rim: 10.,
            origin: [-500., 500.],
            tier,
        }
    }

    fn country(tiles: usize, height: impl Fn(usize, usize) -> f32) -> (Pages, Vec<Post>) {
        let side = tiles * EDGE + 1;
        let mut posts: Vec<_> = (0..side * side)
            .map(|i| {
                let (x, z) = (i % side, i / side);
                Post {
                    point: [x as f32, height(x, z), z as f32],
                    ..Post::default()
                }
            })
            .collect();
        Pages::pack(&GridMeshlet::new(), side, &mut posts)
    }

    #[test]
    fn flat_country_is_empty_and_corners_are_shared_with_identical_normals() {
        assert!(country(4, |_, _| 0.).1.is_empty());
        let (mut pages, base) = country(2, |x, z| (x * x + z * z) as f32);
        let centre: Vec<_> = base.iter().filter(|v| v.point == [8., 128., 8.]).collect();
        assert_eq!(centre.len(), 4);
        for corner in centre {
            assert_eq!(
                corner.normal,
                Vec3::new(-16., 1., -16.).normalize().to_array()
            );
        }
        let stats = pages
            .select(view(1., Some(1)), |b| b.min[0] < 7., |_, _| Err(()))
            .unwrap();
        assert_eq!(&stats[..5], &[4, 2, 0, 0, 0]);
        assert_eq!(pages.draws[0], [[0, 0], [2, 0]]);
    }

    #[test]
    fn detail_tracks_screen_error_and_refines_in_bounded_steps_without_missing_geometry() {
        let (mut pages, _) = country(6, |x, z| {
            if (x % EDGE, z % EDGE) == (1, 1) {
                8.
            } else {
                1.
            }
        });
        for (focal, tier, fine, writes) in [
            (1., Some(0), 0, 0),
            (500., Some(0), 16, 16),
            (500., Some(0), 32, 16),
            (500., Some(0), 36, 4),
            (500., Some(0), 36, 0),
            (1., Some(0), 0, 0),
            (1., None, 36, 0),
        ] {
            let mut bytes = 0;
            let stats = pages
                .select(
                    view(focal, tier),
                    |_| true,
                    |offset, detail| {
                        let size = std::mem::size_of_val(detail);
                        assert_eq!(offset % size, 0);
                        bytes += size;
                        assert!(detail.iter().any(|post| post.point[1] == 8.));
                        Ok::<_, ()>(())
                    },
                )
                .unwrap();
            assert_eq!(&stats[..3], &[36, 36, fine]);
            assert_eq!(stats[4], writes);
            assert_eq!(stats[5], bytes as u32);
            assert!(stats[5] <= stats[6]);
            assert_eq!(pages.draws.iter().map(Vec::len).sum::<usize>(), 36);
        }
    }

    #[test]
    fn level_rim_stays_detailed_when_the_height_residual_is_zero() {
        let (mut pages, _) = country(2, |_, _| 1.);
        let mut current = view(1., Some(0));
        current.origin = [0., 0.];
        current.rim = 4.;
        let stats = pages
            .select(current, |_| true, |_, _| Ok::<_, ()>(()))
            .unwrap();
        assert_eq!(stats[2], 1);
    }
}
