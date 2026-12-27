//! A small, world-aligned texture of temporary grass deformation.

pub const SIZE: usize = 128;
pub const STEP: f32 = 0.125;
const COUNT: usize = SIZE * SIZE;
const RECOVERY_SECONDS: f32 = 1.6;
const MAX_TRACKS: usize = 512;

#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub id: u32,
    pub position: [f32; 2],
    pub radius: f32,
}

#[derive(Clone, Copy, Default)]
struct Cell {
    bend: [f32; 2],
    flatten: f32,
}

impl Cell {
    fn recover(&mut self, amount: f32) {
        if self.flatten > 0.0 {
            self.flatten = (self.flatten - amount).max(0.0);
        }
    }

    fn packed(self) -> u32 {
        // WGSL unpack4x8snorm reads the least significant byte first.
        let snorm = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
        u32::from_le_bytes([
            snorm(self.bend[0] * self.flatten),
            snorm(self.bend[1] * self.flatten),
            snorm(self.flatten),
            0,
        ])
    }
}

pub struct Imprint {
    cells: Vec<Cell>,
    pixels: Vec<u32>,
    // Each row holds its first and one-past-last recovering texel. Keep
    // unquantized marks active even when they already pack to zero.
    spans: [(usize, usize); SIZE],
    previous: Vec<Contact>,
    current: Vec<Contact>,
    corner: [f32; 2],
    initialized: bool,
    shifted: bool,
}

impl Default for Imprint {
    fn default() -> Self {
        Self {
            cells: vec![Cell::default(); COUNT],
            pixels: vec![0; COUNT],
            spans: [(SIZE, 0); SIZE],
            previous: Vec::with_capacity(MAX_TRACKS),
            current: Vec::with_capacity(MAX_TRACKS),
            corner: [0.0; 2],
            initialized: false,
            shifted: false,
        }
    }
}

impl Imprint {
    /// Forget previous bodies and marks on a teleport or option change.
    /// The next advance always requests a new upload, even on empty ground.
    pub fn clear(&mut self) {
        self.cells.fill(Cell::default());
        self.pixels.fill(0);
        self.spans.fill((SIZE, 0));
        self.previous.clear();
        self.current.clear();
        self.initialized = false;
        self.shifted = false;
    }

    /// Translate the texture and body histories together across a floating-origin handoff.
    pub fn shift(&mut self, delta: [f32; 2]) {
        if !delta.iter().all(|v| v.is_finite()) {
            return;
        }
        if self.initialized && delta != [0.0; 2] {
            for (axis, offset) in delta.into_iter().enumerate() {
                self.corner[axis] += offset;
                for body in &mut self.previous {
                    body.position[axis] += offset;
                }
            }
            self.shifted = true;
        }
    }

    /// Position of the center of the first texel, in render-plane coordinates.
    pub fn corner(&self) -> [f32; 2] {
        self.corner
    }

    /// Row-major cells, packed like WGSL pack4x8snorm.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Recover the existing impressions, scroll to the focus, and stamp this
    /// frame's bodies. Returns true whenever the texture or its origin changed.
    pub fn advance(&mut self, focus: [f32; 2], bodies: &[Contact], dt_seconds: f32) -> bool {
        let mut changed = std::mem::take(&mut self.shifted);
        if !focus.iter().all(|v| v.is_finite()) {
            return changed;
        }
        let dt = if dt_seconds.is_finite() {
            dt_seconds.max(0.0)
        } else {
            0.0
        };
        let half = (SIZE / 2) as f32 * STEP;
        if !self.initialized {
            self.corner = focus.map(|v| (v / STEP).round() * STEP - half);
            self.initialized = true;
            changed = true;
        } else {
            let offset = std::array::from_fn(|axis| {
                ((focus[axis] - half - self.corner[axis]) / STEP).round() as i32
            });
            changed |= self.scroll(offset);
        }

        for (row, &(lo, hi)) in self
            .cells
            .as_chunks_mut::<SIZE>()
            .0
            .iter_mut()
            .zip(&self.spans)
        {
            if lo < hi {
                for cell in &mut row[lo..hi] {
                    cell.recover(dt / RECOVERY_SECONDS);
                }
            }
        }
        for body in bodies {
            if !body.position.iter().all(|v| v.is_finite())
                || !body.radius.is_finite()
                || body.radius <= 0.0
            {
                continue;
            }
            let mut start = body.position;
            // A genuine dash travels at most about 14 m/s in the Mob Pit.
            // Small tolerance accommodates network interpolation; long gaps
            // and discontinuities begin a fresh imprint at the destination.
            if dt <= 0.2 {
                let max_sweep = (20.0 * dt + 0.35).clamp(0.75, 3.0);
                if let Some(last) = self.previous.iter().find(|last| last.id == body.id) {
                    let delta = subtract(body.position, last.position);
                    if dot(delta, delta) <= max_sweep * max_sweep {
                        start = last.position;
                    }
                }
            }
            self.stamp(start, body.position, body.radius);
            if self.current.len() < MAX_TRACKS {
                self.current.push(*body);
            }
        }
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();

        for (z, span) in self.spans.iter_mut().enumerate() {
            let (lo, hi) = *span;
            *span = (SIZE, 0);
            for x in lo..hi {
                let i = z * SIZE + x;
                let cell = self.cells[i];
                let packed = if cell.flatten > 0. {
                    span.0 = span.0.min(x);
                    span.1 = x + 1;
                    cell.packed()
                } else {
                    0
                };
                if self.pixels[i] != packed {
                    self.pixels[i] = packed;
                    changed = true;
                }
            }
        }
        changed
    }

    fn scroll(&mut self, [dx, dz]: [i32; 2]) -> bool {
        if dx == 0 && dz == 0 {
            return false;
        }
        self.corner[0] += dx as f32 * STEP;
        self.corner[1] += dz as f32 * STEP;
        // The whole texture moves. Repack only the retained spans below.
        self.pixels.fill(0);
        if dx.unsigned_abs() >= SIZE as u32 || dz.unsigned_abs() >= SIZE as u32 {
            self.cells.fill(Cell::default());
            self.spans.fill((SIZE, 0));
            return true;
        }

        // Move the retained rectangle in-place, ordering rows so their
        // destination does not overwrite an unvisited source row.
        let src_x = dx.max(0) as usize;
        let dst_x = (-dx).max(0) as usize;
        let src_z = dz.max(0) as usize;
        let dst_z = (-dz).max(0) as usize;
        let width = SIZE - dx.unsigned_abs() as usize;
        let height = SIZE - dz.unsigned_abs() as usize;
        for step in 0..height {
            let row = if dz < 0 { height - step - 1 } else { step };
            let src = (src_z + row) * SIZE + src_x;
            let dst = (dst_z + row) * SIZE + dst_x;
            self.cells.copy_within(src..src + width, dst);
            let shift = |x: usize| x.saturating_sub(src_x).min(width) + dst_x;
            let (lo, hi) = self.spans[src_z + row];
            self.spans[dst_z + row] = (shift(lo), shift(hi));
        }

        self.spans[..dst_z].fill((SIZE, 0));
        self.spans[dst_z + height..].fill((SIZE, 0));
        self.cells[..dst_z * SIZE].fill(Cell::default());
        self.cells[(dst_z + height) * SIZE..].fill(Cell::default());
        for row in dst_z..dst_z + height {
            let start = row * SIZE;
            self.cells[start..start + dst_x].fill(Cell::default());
            self.cells[start + dst_x + width..start + SIZE].fill(Cell::default());
        }
        true
    }

    fn stamp(&mut self, start: [f32; 2], end: [f32; 2], radius: f32) {
        let delta = subtract(end, start);
        let length_squared = dot(delta, delta);
        let extent =
            |axis: usize, bound: f32| ((bound - self.corner[axis]) / STEP).clamp(0.0, SIZE as f32);
        let lo: [usize; 2] = std::array::from_fn(|axis| {
            extent(axis, start[axis].min(end[axis]) - radius).ceil() as usize
        });
        let hi: [usize; 2] = std::array::from_fn(|axis| {
            (extent(axis, start[axis].max(end[axis]) + radius).floor() as usize + 1).min(SIZE)
        });
        if lo[0] >= hi[0] {
            return;
        }
        for z in lo[1]..hi[1] {
            let span = &mut self.spans[z];
            span.0 = span.0.min(lo[0]);
            span.1 = span.1.max(hi[0]);
            for x in lo[0]..hi[0] {
                let point = [
                    self.corner[0] + x as f32 * STEP,
                    self.corner[1] + z as f32 * STEP,
                ];
                let relative = subtract(point, start);
                let t = if length_squared > 0.000001 {
                    (dot(relative, delta) / length_squared).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let radial = [relative[0] - t * delta[0], relative[1] - t * delta[1]];
                let distance = dot(radial, radial).sqrt();
                if distance >= radius {
                    continue;
                }
                let fraction = 1.0 - distance / radius;
                let flatten = fraction * fraction * (3.0 - 2.0 * fraction);
                let cell = &mut self.cells[z * SIZE + x];
                if flatten >= cell.flatten {
                    let bend = if distance > 0.000001 {
                        radial.map(|v| v / distance)
                    } else if length_squared > 0.000001 {
                        // On the swept centerline, press toward the direction of travel.
                        delta.map(|v| v / length_squared.sqrt())
                    } else {
                        cell.bend
                    };
                    *cell = Cell { bend, flatten };
                }
            }
        }
    }
}

fn subtract(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(id: u32, x: f32, z: f32) -> Contact {
        Contact {
            id,
            position: [x, z],
            radius: 0.375,
        }
    }

    fn at(map: &Imprint, x: f32, z: f32) -> u32 {
        let [left, top] = map.corner();
        let x = ((x - left) / STEP).round() as usize;
        let z = ((z - top) / STEP).round() as usize;
        map.pixels()[z * SIZE + x]
    }

    fn flatten(pixel: u32) -> u8 {
        pixel.to_le_bytes()[2]
    }

    #[test]
    fn idle_texture_only_changes_on_initialization_or_movement() {
        let mut map = Imprint::default();
        assert!(map.advance([0.0; 2], &[], 0.0));
        assert!(!map.advance([0.02, -0.02], &[], 0.1));
        assert!(map.advance([STEP, 0.0], &[], 0.1));
        assert!(map.pixels().iter().all(|&p| p == 0));
    }

    #[test]
    fn body_bends_outward_and_sweeps_between_frames() {
        let mut map = Imprint::default();
        map.advance([0.0; 2], &[body(1, -1.0, 0.0)], 0.0);
        let right = at(&map, -0.875, 0.0).to_le_bytes();
        let left = at(&map, -1.125, 0.0).to_le_bytes();
        assert!(right[0] as i8 > 0 && (left[0] as i8) < 0);
        assert_eq!(flatten(at(&map, 0.0, 0.0)), 0);
        map.advance([0.0; 2], &[body(1, 1.0, 0.0)], 0.15);
        assert_eq!(flatten(at(&map, 0.0, 0.0)), 127);
        assert_eq!(flatten(at(&map, 0.0, 0.5)), 0);
    }

    #[test]
    fn teleports_new_ids_and_reappearing_ids_do_not_sweep() {
        for case in 0..3 {
            let mut map = Imprint::default();
            map.advance([0.0; 2], &[body(1, -1.0, 0.0)], 0.0);
            let (end, dt) = match case {
                0 => (body(1, 1.0, 0.0), 0.016),
                1 => (body(2, 1.0, 0.0), 0.15),
                _ => {
                    map.advance([0.0; 2], &[], 0.016);
                    (body(1, 1.0, 0.0), 0.15)
                }
            };
            map.advance([0.0; 2], &[end], dt);
            assert_eq!(flatten(at(&map, 0.0, 0.0)), 0);
            assert_eq!(flatten(at(&map, 1.0, 0.0)), 127);
        }
    }

    #[test]
    fn clear_drops_impressions_and_previous_body_paths() {
        let mut map = Imprint::default();
        map.advance([0.; 2], &[body(1, 0., 0.)], 0.016);
        map.clear();
        assert!(map.advance([0.; 2], &[body(1, 1., 0.)], 0.05));
        assert_eq!(at(&map, 0., 0.), 0);
        assert_ne!(at(&map, 1., 0.), 0);
    }

    #[test]
    fn recovery_uses_elapsed_time_without_quantization_loss() {
        for frames in [1, 16, 48, 96] {
            let mut map = Imprint::default();
            map.advance([0.0; 2], &[body(1, 0.0, 0.0)], 0.0);
            for _ in 0..frames {
                map.advance([0.0; 2], &[], 0.8 / frames as f32);
            }
            assert!((63..=64).contains(&flatten(at(&map, 0.0, 0.0))));
            map.advance([0.0; 2], &[], 0.81);
            assert!(map.pixels().iter().all(|&p| p == 0));
        }
    }

    #[test]
    fn shift_translates_map_and_sweep_history() {
        let mut map = Imprint::default();
        map.advance([0.0; 2], &[body(1, -1.0, 0.0)], 0.0);
        let initial = map.corner();
        let delta = [120.37, -119.62];
        map.shift(delta);
        assert_eq!(map.corner(), [initial[0] + delta[0], initial[1] + delta[1]]);
        assert!(map.advance(delta, &[body(1, delta[0] + 1.0, delta[1])], 0.15));
        assert_eq!(flatten(at(&map, delta[0], delta[1])), 127);
        assert!(flatten(at(&map, delta[0] - 1.0, delta[1])) > 0);
    }

    #[test]
    fn moving_spans_match_full_texture_recovery_at_every_edge() {
        let mut map = Imprint::default();
        let mut dense = Imprint::default();
        for frame in 0..150 {
            let t = frame as f32 * 0.12;
            let focus = [4. * t.sin(), 3. * t.cos()];
            let bodies = [
                body(1, 5., -5.),
                body(2, -5., 5.),
                body(3, t.sin(), t.cos()),
            ];
            let bodies = if frame < 100 { &bodies[..] } else { &[] };
            dense.spans.fill((0, SIZE));
            let reference = dense.advance(focus, bodies, 0.04);
            assert_eq!(map.advance(focus, bodies, 0.04), reference, "frame {frame}");
            assert_eq!(map.pixels(), dense.pixels(), "frame {frame}");
        }
        assert!(map.spans.iter().all(|&(lo, hi)| lo >= hi));
        assert!(map.pixels().iter().all(|&pixel| pixel == 0));
    }

    #[test]
    fn scrolling_keeps_retained_cells_and_clears_exposed_edges() {
        let mut map = Imprint::default();
        map.advance([0.0; 2], &[body(1, 0.0, 0.0), body(2, -7.875, -7.875)], 0.0);
        let center = at(&map, 0.125, 0.0);
        for focus in [[0.5, 0.5], [0.25, -0.25], [-0.5, -0.5], [0.0, 0.0]] {
            assert!(map.advance(focus, &[], 0.0));
            assert_eq!(at(&map, 0.125, 0.0), center);
        }
        assert_eq!(flatten(at(&map, -7.875, -7.875)), 0);
        assert_eq!(flatten(at(&map, 7.875, 7.875)), 0);
        map.advance([32.0, 0.0], &[], 0.0);
        assert!(map.pixels().iter().all(|&p| p == 0));
    }
}
