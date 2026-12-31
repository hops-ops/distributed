//! Where the view opens what is in its way.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3;
use distributed_game_three::visibility::Hierarchy;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as Vector3;
use std::ops::Range;

/// Where `sight_mask` in `sight.wgsl` and `opened` in `ruin/rooms.wgsl` leave
/// out what stands. Both are 0 wherever this says that there are none.
pub(crate) struct Holes {
    pub eye: Vector3,
    pub ahead: Vector3,
    pub hero: f64,
    /// Whether its room goes out of sight or comes in (`sight_fog`).
    pub fading: bool,
}

impl Holes {
    /// Whether there may be some within `radius` of a place.
    pub fn reach(&self, center: Vector3, radius: f64) -> bool {
        if self.fading {
            return true;
        }
        let to = center - self.eye;
        if self.hero < 0.25 {
            return false;
        }
        // All that is close in front of the eye, however wide the view is.
        let close = (0.18 * self.hero).clamp(1.35, 3.6) + 0.84;
        let deep = to.dot(self.ahead);
        let beside = to - self.ahead * deep.clamp(0., self.hero);
        deep - radius < close || beside.length() - radius < 3.4
    }

    /// A fixed wall has no foliage or object-wide cutaway. Test the whole
    /// strip against the foreground slab and the sight line in opened().
    fn front(&self, root: Vector3, min: Vector3, max: Vector3) -> bool {
        // present() moves positions .30 m toward the player before looking
        // up their room. Keep the mask near an edge in case the next room
        // is fading, even when this room has finished its transition.
        let edge = f64::from(game_sim::arena::HALF) - 0.3;
        if self.fading || min.x.min(min.z) <= -edge || max.x.max(max.z) >= edge {
            return true;
        }
        let hero = f64::from(self.hero as f32);
        if hero < 0.25 {
            return false;
        }
        let eye = self.eye - root;
        let depth = ((min + max) * 0.5 - eye).dot(self.ahead);
        let extent = ((max - min) * 0.5).dot(self.ahead.abs());
        let (first, last) = (depth - extent, depth + extent);
        if last < 0. {
            return false;
        }
        if first <= (0.18 * hero).clamp(1.35, 3.6) + 0.84 {
            return true;
        }
        if first > hero {
            return false;
        }
        // Every cut beyond that slab lies within 3.4 m of the sight line,
        // before the hero. Bound that part of the segment by a second box.
        let a = eye + self.ahead * first;
        let b = eye + self.ahead * last.min(hero);
        let gap = (min - a.max(b)).max(a.min(b) - max).max(Vector3::ZERO);
        gap.length_squared() <= 3.4 * 3.4
    }

    /// In index order, mark the solid stretches of facade that can skip
    /// the fragment cutaway. A strip may straddle more than one building,
    /// so a single open span often covers almost the entire city block.
    /// Keep the three longest solid runs. This bounds even a busy block
    /// at seven draws, without splitting the buffers or sorting triangles.
    pub fn front_groups(
        &self,
        root: Vector3,
        strips: &Hierarchy,
        stride: usize,
        draw: Range<usize>,
        count: usize,
    ) -> impl Iterator<Item = (Range<usize>, bool)> + Clone {
        let mut solid = [const { 0..0 }; 3];
        let mut keep = |run: Range<usize>| {
            let least = solid.iter_mut().min_by_key(|r| r.len()).unwrap();
            if run.len() > least.len() {
                *least = run;
            }
        };
        let mut cursor = draw.start;
        strips.visit(
            |b| self.front(root, Vector3::from_array(b.min), Vector3::from_array(b.max)),
            |i, _| {
                let start = i * stride;
                if start < draw.end && start + stride > draw.start {
                    keep(cursor..start);
                    cursor = start + stride;
                }
            },
        );
        keep(cursor..draw.end);
        solid.sort_unstable_by_key(|r| r.start);

        // Shadow draws don't use the camera's draw range. Extend the two
        // outer groups to cover the complete buffer for the light as well.
        let mut at = 0;
        solid
            .into_iter()
            .filter(|r| !r.is_empty())
            .chain(std::iter::once(count..count))
            .flat_map(move |r| {
                let start = if r.start == draw.start { 0 } else { r.start };
                let end = if r.end == draw.end { count } else { r.end };
                let pair = [(at..start, false), (start..end, true)];
                at = end;
                pair
            })
            .filter(|(r, _)| !r.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_groups_cover_the_shadow_and_keep_every_visible_cutaway() {
        use distributed_game_three::visibility::Bounds;
        let holes = Holes {
            eye: Vector3::ZERO,
            ahead: Vector3::NEG_Z,
            hero: 6.,
            fading: false,
        };
        let groups = |mask: &str, draw: Range<usize>, count| {
            let tree = Hierarchy::new(
                mask.bytes()
                    .map(|c| {
                        let z = if c == b'x' { -2. } else { -12. };
                        Bounds {
                            min: [-1., -1., z],
                            max: [1., 1., z + 1.],
                        }
                    })
                    .collect(),
            );
            holes
                .front_groups(Vector3::ZERO, &tree, 6, draw, count)
                .collect::<Vec<_>>()
        };
        assert_eq!(groups("x..x", 6..18, 24), [(0..24, true)]);
        assert_eq!(groups(".xx.", 6..18, 24), [(0..24, false)]);
        // The smallest solid run stays masked. A partial last strip
        // contributes only the indices actually present in the buffer.
        assert_eq!(
            groups("..x.x...x..", 0..63, 63),
            [
                (0..12, true),
                (12..30, false),
                (30..48, true),
                (48..54, false),
                (54..63, true)
            ]
        );
        assert_eq!(
            groups("x..x..x", 6..36, 42),
            [(0..18, true), (18..24, false), (24..42, true)]
        );
    }

    #[test]
    fn wall_strips_keep_the_cutaway_and_the_fade_at_a_room_handoff() {
        let mut holes = Holes {
            eye: Vector3::new(0., 2., 0.),
            ahead: Vector3::NEG_Z,
            hero: 8.,
            fading: false,
        };
        let strip = |holes: &Holes, root, x, z| {
            let center = Vector3::new(x, 2., z);
            holes.front(root, center - Vector3::ONE, center + Vector3::ONE)
        };
        let here = Vector3::ZERO;
        // The near plane, a wall beside the lens and one over the hero.
        assert!(strip(&holes, here, 0., -0.5));
        assert!(strip(&holes, here, 9., -2.5));
        assert!(strip(&holes, here, 4., -7.));
        assert!(!strip(&holes, here, 6., -7.));
        assert!(!strip(&holes, here, 0., -11.));
        assert!(!strip(&holes, here, 0., 3.));
        // Rebase the same camera and building together.
        let root = Vector3::new(40., 0., -40.);
        holes.eye += root;
        assert!(strip(&holes, root, 4., -7.));
        assert!(!strip(&holes, root, 6., -7.));
        holes.hero = 0.;
        assert!(!strip(&holes, root, 0., -1.));
        // A point on the boundary can sample the next room's fade.
        assert!(strip(&holes, root, 18.75, -7.));
        holes.fading = true;
        assert!(strip(&holes, root, 0., -11.));
    }

    #[test]
    fn angled_walls_cut_by_the_shader_always_keep_the_mask() {
        let eye = Vector3::new(2., 7., 3.);
        let dirs = [Vector3::new(-0.8, -0.3, -0.7), Vector3::new(0.4, -0.7, 0.3)];
        for ahead in dirs.map(Vector3::normalize) {
            let right = ahead.cross(Vector3::Y).normalize();
            let up = right.cross(ahead);
            for hero in [0.25, 9., 20.] {
                let holes = Holes {
                    eye,
                    ahead,
                    hero,
                    fading: false,
                };
                for i in 1..100 {
                    let depth = i as f64 * 0.2;
                    let foreground = depth < (hero * 0.18).clamp(1.35, 3.6) + 0.84;
                    if !foreground && depth >= hero - 0.2 {
                        continue;
                    }
                    for side in [-1., 1.] {
                        let width = if foreground { 8. } else { 3.39 };
                        let p = eye + depth * ahead + side * width * (0.6 * up + 0.8 * right);
                        let root = Vector3::ZERO;
                        let local = p - root;
                        assert!(holes.front(
                            root,
                            local - Vector3::splat(0.01),
                            local + Vector3::splat(0.01)
                        ));
                    }
                }
            }
        }
    }

    #[test]
    fn only_what_is_in_the_way_or_goes_out_of_sight_may_have_holes() {
        let mut holes = Holes {
            eye: Vector3::new(0., 2., 0.),
            ahead: Vector3::NEG_Z,
            hero: 8.,
            fading: false,
        };
        let open = |holes: &Holes, x, z| holes.reach(Vector3::new(x, 2., z), 1.);
        // Between the eye and the hero, and beside the eye.
        assert!(open(&holes, 1., -5.) && open(&holes, 12., -2.5));
        // Beside the hero, behind them and further on.
        assert!(!open(&holes, 6., -7.) && !open(&holes, 0., -13.));
        assert!(!open(&holes, 0., -51.));
        // Nothing is in the way in the first person.
        holes.hero = 0.;
        assert!(!open(&holes, 0., -2.));
        holes.fading = true;
        assert!(open(&holes, 0., -51.));
    }
}
