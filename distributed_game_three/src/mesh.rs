//! CPU mesh data: heightfields, wedges, indexed triangles. The wasm32
//! backend uploads [`MeshData`] to `BufferGeometry`.

/// Indexed triangle mesh in three-rs Y-up.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshData {
    /// xyzxyz… positions.
    pub positions: Vec<f32>,
    /// uvuv… texture coordinates.
    pub uvs: Vec<f32>,
    /// Triangle indices.
    pub indices: Vec<u32>,
}

impl MeshData {
    /// A single triangle used when a heightfield has nothing to draw.
    #[must_use]
    pub fn degenerate() -> Self {
        Self {
            positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            uvs: vec![0.0; 6],
            indices: vec![0, 1, 2],
        }
    }

    /// Vertex count (`positions.len() / 3`).
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.positions.len() / 3
    }
}

/// Regular height samples on the game floor.
#[derive(Clone, Debug, PartialEq)]
pub struct Heightfield {
    /// First sample x (game).
    pub min_x: f32,
    /// First sample y (game).
    pub min_y: f32,
    /// Sample spacing.
    pub cell: f32,
    /// Samples along x.
    pub nx: u16,
    /// Samples along y.
    pub ny: u16,
    /// Heights row by row (`y` outer). Values below [`Self::hole_below`] are holes.
    pub heights: Vec<f32>,
    /// Heights strictly below this are holes (Mob Pit uses `-100`).
    pub hole_below: f32,
}

impl Heightfield {
    /// Bilinear height at game `(x, y)`, or `0` outside the grid / over a hole.
    #[must_use]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        if self.cell <= 0.0 || self.nx < 2 || self.ny < 2 {
            return 0.0;
        }
        let fx = (x - self.min_x) / self.cell;
        let fy = (y - self.min_y) / self.cell;
        let i = fx.floor() as i32;
        let j = fy.floor() as i32;
        if i < 0 || j < 0 || i + 1 >= i32::from(self.nx) || j + 1 >= i32::from(self.ny) {
            return 0.0;
        }
        let at = |column: i32, row: i32| -> f32 {
            self.heights[row as usize * usize::from(self.nx) + column as usize]
        };
        let (c0, c1, c2, c3) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        if c0 < self.hole_below
            || c1 < self.hole_below
            || c2 < self.hole_below
            || c3 < self.hole_below
        {
            return 0.0;
        }
        let u = fx - i as f32;
        let v = fy - j as f32;
        (c0 * (1.0 - u) + c1 * u) * (1.0 - v) + (c2 * (1.0 - u) + c3 * u) * v
    }

    /// Triangle mesh of the samples. Hole quads are skipped. Empty results
    /// become [`MeshData::degenerate`].
    #[must_use]
    pub fn mesh(&self) -> MeshData {
        let nx = usize::from(self.nx);
        let ny = usize::from(self.ny);
        if nx < 2 || ny < 2 || self.heights.len() < nx * ny {
            return MeshData::degenerate();
        }
        let mut positions = Vec::with_capacity(nx * ny * 3);
        let mut uvs = Vec::with_capacity(nx * ny * 2);
        for row in 0..ny {
            for column in 0..nx {
                let x = self.min_x + column as f32 * self.cell;
                let y = self.min_y + row as f32 * self.cell;
                let height = self.heights[row * nx + column];
                let up = if height < self.hole_below {
                    0.0
                } else {
                    height
                };
                positions.extend([x, up, y]);
                uvs.extend([
                    column as f32 / (nx - 1) as f32,
                    row as f32 / (ny - 1) as f32,
                ]);
            }
        }
        let mut indices = Vec::new();
        for row in 0..ny - 1 {
            for column in 0..nx - 1 {
                let a = (row * nx + column) as u32;
                let corners = [a, a + 1, a + nx as u32, a + nx as u32 + 1];
                if corners
                    .iter()
                    .any(|index| self.heights[*index as usize] < self.hole_below)
                {
                    continue;
                }
                // Counter-clockwise from +Y so the front face is the lit
                // ground. The opposite winding is culled from above and
                // leaves the sky showing through.
                indices.extend([
                    a,
                    a + nx as u32,
                    a + nx as u32 + 1,
                    a,
                    a + nx as u32 + 1,
                    a + 1,
                ]);
            }
        }
        if indices.is_empty() {
            return MeshData::degenerate();
        }
        MeshData {
            positions,
            uvs,
            indices,
        }
    }
}

/// Axis-aligned ramp wedge on the game floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wedge {
    /// Lowest x.
    pub x0: f32,
    /// Lowest y.
    pub y0: f32,
    /// Highest x.
    pub x1: f32,
    /// Highest y.
    pub y1: f32,
    /// Height of the high edge.
    pub height: f32,
    /// Climb direction: 0 +x · 1 −x · 2 +y · 3 −y.
    pub uphill: u8,
}

impl Wedge {
    /// Closed wedge: top quad plus four sides.
    #[must_use]
    pub fn mesh(self) -> MeshData {
        let corners = [
            (self.x0, self.y0),
            (self.x1, self.y0),
            (self.x1, self.y1),
            (self.x0, self.y1),
        ];
        let high = |index: usize| match self.uphill {
            0 => index == 1 || index == 2,
            1 => index == 0 || index == 3,
            2 => index == 2 || index == 3,
            _ => index == 0 || index == 1,
        };
        let mut positions = Vec::new();
        let mut indices = Vec::new();
        let mut push_quad = |quad: [[f32; 3]; 4]| {
            let base = (positions.len() / 3) as u32;
            for point in quad {
                positions.extend(point);
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        };
        let top: [[f32; 3]; 4] = std::array::from_fn(|index| {
            let (x, y) = corners[index];
            let up = if high(index) { self.height } else { 0.0 };
            [x, up, y]
        });
        let bottom: [[f32; 3]; 4] = std::array::from_fn(|index| {
            let (x, y) = corners[index];
            [x, 0.0, y]
        });
        push_quad(top);
        for index in 0..4 {
            let next = (index + 1) % 4;
            push_quad([bottom[index], bottom[next], top[next], top[index]]);
        }
        let uvs = vec![0.0; (positions.len() / 3) * 2];
        MeshData {
            positions,
            uvs,
            indices,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Heightfield {
        Heightfield {
            min_x: 0.0,
            min_y: 0.0,
            cell: 1.0,
            nx: 2,
            ny: 2,
            heights: vec![0.0, 1.0, 2.0, 3.0],
            hole_below: -100.0,
        }
    }

    #[test]
    fn heightfield_sample_is_bilinear_at_the_centre() {
        let height = flat().sample(0.5, 0.5);
        assert!((height - 1.5).abs() < 1e-5, "height {height}");
    }

    #[test]
    fn heightfield_mesh_emits_two_triangles_for_one_quad() {
        let mesh = flat().mesh();
        assert_eq!(mesh.vertex_count(), 4);
        assert_eq!(mesh.indices.len(), 6);
    }

    #[test]
    fn heightfield_mesh_faces_up_so_the_ground_is_not_culled() {
        let mesh = flat().mesh();
        let point = |index: u32| {
            let i = index as usize * 3;
            [
                mesh.positions[i],
                mesh.positions[i + 1],
                mesh.positions[i + 2],
            ]
        };
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let a = point(triangle[0]);
            let b = point(triangle[1]);
            let c = point(triangle[2]);
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let ny = ab[2] * ac[0] - ab[0] * ac[2];
            assert!(ny > 0.0, "heightfield triangle must face +Y, ny={ny}");
        }
    }

    #[test]
    fn heightfield_mesh_skips_a_hole_quad() {
        let mut field = flat();
        field.heights[0] = -1000.0;
        let mesh = field.mesh();
        assert_eq!(mesh, MeshData::degenerate());
    }

    #[test]
    fn wedge_mesh_has_five_quads() {
        let mesh = Wedge {
            x0: 0.0,
            y0: 0.0,
            x1: 2.0,
            y1: 1.0,
            height: 1.5,
            uphill: 0,
        }
        .mesh();
        assert_eq!(mesh.vertex_count(), 20);
        assert_eq!(mesh.indices.len(), 30);
    }
}
